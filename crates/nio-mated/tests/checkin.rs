use nio_api::WorkspaceScope;
use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest};
use nio_auth::{SavedLogin, WebLogin};
use nio_fetch::{HttpRequest, HttpResponse, Transport};
use nio_mated::checkin::{
    assert_checkin_payload, checkin_slot_for, confirmed_today, extract_checkin_fields,
    has_checkin_login, load_checkin_fetch_config, local_day_key, ms_until_next_checkin_wake,
    next_checkin_slot, normalize_checkin_payload, persist_checkin_from_payload, run_card_step_with,
    run_checkin_force, run_checkin_if_due, run_checkin_job_with, run_checkin_once,
    run_radio_step_with, should_run_checkin_now, CheckinJob, RenewHook, CHECKIN_HOUR,
    CHECKIN_RETRY_COOLDOWN_MS, DEFAULT_CHECKIN_URL, DEFAULT_USER_AGENT, HISTORY_LIMIT, SUBMIT_URL,
};
use nio_mated::radio::{parse_radio_checkin, parse_radio_rewards, run_radio_checkin_with, GATEWAY};
use nio_mated::sign_card::GATEWAY as SIGN_CARD_GATEWAY;
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nio-checkin-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

struct MockTransport {
    requests: Mutex<Vec<HttpRequest>>,
    responses: Mutex<VecDeque<HttpResponse>>,
}

impl MockTransport {
    fn new(responses: Vec<HttpResponse>) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into()),
        }
    }
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request);
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| "no queued response".to_string())
    }
}

fn http_body(status: u16, body: String) -> HttpResponse {
    HttpResponse {
        status,
        body: body.into_bytes(),
    }
}

fn ok_payload(checked_in: bool, days: i64, extra: Value) -> String {
    let mut body = json!({
        "result_code": "success",
        "data": {"checked_in": checked_in, "continuous_days": days}
    });
    if let (Some(target), Some(source)) = (body.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            target.insert(key.clone(), value.clone());
        }
    }
    body.to_string()
}

fn env_job(root: &Path, envs: &[(&str, &str)], now: i64) -> CheckinJob {
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    CheckinJob::new(data.clone(), data.clone(), data, env(envs), None, now)
}

fn session_login(expires_at: Option<i64>) -> SavedLogin {
    SavedLogin {
        token: "tok_session_old_1234567890".into(),
        expires_at,
        user_id: "user-1".into(),
        partition: None,
        device_id: "device-1".into(),
        profile: "profile-1".into(),
        cars: Vec::new(),
        vehicle_id: Some("vehicle-1".into()),
        brand: Default::default(),
        last_renewed_at: None,
    }
}

// ---------------------------------------------------------------- loopback server

type Handler = dyn Fn(usize, &str) -> (u16, String) + Send + Sync + 'static;

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        let n = socket.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..pos]).to_string();
            let length = head
                .lines()
                .find_map(|line| {
                    let lower = line.to_ascii_lowercase();
                    lower
                        .strip_prefix("content-length:")
                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                })
                .unwrap_or(0);
            if buf.len() >= pos + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

async fn spawn_server(
    expected: usize,
    handler: impl Fn(usize, &str) -> (u16, String) + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = captured.clone();
    let handler: Arc<Handler> = Arc::new(handler);
    let handle = tokio::spawn(async move {
        for idx in 0..expected {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let request = read_request(&mut socket).await;
            captured_clone.lock().unwrap().push(request.clone());
            let (status, body) = handler(idx, &request);
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (
        format!("http://127.0.0.1:{}", addr.port()),
        captured,
        handle,
    )
}

fn request_line(request: &str) -> &str {
    request.lines().next().unwrap_or("")
}

// ---------------------------------------------------------------- config / URL

#[test]
fn config_and_url_building_follow_node_parity() {
    assert!(!has_checkin_login(&env(&[]), false));
    assert!(has_checkin_login(
        &env(&[("NIO_CHECKIN_ACCESS_TOKEN", " tok ")]),
        false
    ));
    assert!(has_checkin_login(&env(&[]), true));

    let config = load_checkin_fetch_config(
        &env(&[
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890"),
            ("NIO_CHECKIN_USER_AGENT", "custom-ua"),
        ]),
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.url, DEFAULT_CHECKIN_URL);
    assert_eq!(
        config.headers["Authorization"],
        "Bearer tok_checkin_1234567890"
    );
    assert_eq!(config.headers["User-Agent"], "custom-ua");
    assert_eq!(config.headers["Accept"], "application/json");

    // Fallback token order and custom URL rules.
    let config = load_checkin_fetch_config(
        &env(&[
            ("NIO_VEHICLE_ACCESS_TOKEN", "tok_vehicle"),
            ("NIO_ACCESS_TOKEN", "tok_other"),
            (
                "NIO_CHECKIN_API_URL",
                "https://example.test/custom?event=checkin",
            ),
            (
                "NIO_CHECKIN_API_HEADERS",
                r#"{"X-Trace":"1","Authorization":"Bearer from-json"}"#,
            ),
        ]),
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.url, "https://example.test/custom?event=checkin");
    assert_eq!(config.headers["Authorization"], "Bearer from-json");
    assert_eq!(config.headers["X-Trace"], "1");
    assert_eq!(config.headers["User-Agent"], DEFAULT_USER_AGENT);

    let config = load_checkin_fetch_config(
        &env(&[
            ("NIO_ACCESS_TOKEN", "tok_other"),
            (
                "NIO_CHECKIN_API_URL",
                "https://example.test/award_cn/checkin?x=1",
            ),
        ]),
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.url, DEFAULT_CHECKIN_URL);

    let err = load_checkin_fetch_config(
        &env(&[
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_x"),
            ("NIO_CHECKIN_API_HEADERS", "not json"),
        ]),
        false,
    )
    .unwrap_err();
    assert_eq!(err, "NIO_CHECKIN_API_HEADERS 不是合法 JSON");

    assert!(load_checkin_fetch_config(&env(&[]), false)
        .unwrap()
        .is_none());

    // Active session ignores custom URL and env tokens but still reports a config.
    let config = load_checkin_fetch_config(
        &env(&[
            ("NIO_CHECKIN_ACCESS_TOKEN", "tok_env"),
            ("NIO_CHECKIN_API_URL", "https://example.test/custom"),
        ]),
        true,
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.url, DEFAULT_CHECKIN_URL);
    assert_eq!(config.headers["User-Agent"], DEFAULT_USER_AGENT);
    assert!(!config.headers.contains_key("Authorization"));
}

// ---------------------------------------------------------------- payload

#[test]
fn payload_extract_assert_and_normalize_match_node() {
    let nested = json!({
        "result_code": "success",
        "server_time": 1234,
        "data": {"checked_in": {"checked": "true", "days": "5"}},
        "request_id": "req-1"
    });
    assert_eq!(extract_checkin_fields(&nested), Some((true, 5)));
    let normalized = normalize_checkin_payload(&nested, 9999).unwrap();
    assert_eq!(normalized["checked_in"], true);
    assert_eq!(normalized["continuous_days"], 5);
    assert_eq!(normalized["server_time"], 1234);
    assert_eq!(normalized["request_id"], "req-1");

    // Legacy top-level numeric flags and string days; server_time falls back to now.
    let flat = json!({"checked_in": 0, "continuousDays": "7"});
    assert_eq!(extract_checkin_fields(&flat), Some((false, 7)));
    let normalized = normalize_checkin_payload(&flat, 9999).unwrap();
    assert_eq!(normalized["server_time"], 9999);
    assert_eq!(normalized["request_id"], Value::Null);
    assert_eq!(normalized["checked_in"], false);
    assert_eq!(normalized["continuous_days"], 7);

    assert!(extract_checkin_fields(&json!({"result_code": "success"})).is_none());
    assert_eq!(
        normalize_checkin_payload(&json!({"result_code": "success"}), 1).unwrap_err(),
        "签到状态未确认，响应缺少 checked_in"
    );

    assert!(assert_checkin_payload(&json!({"result_code": "success"})).is_ok());
    assert!(assert_checkin_payload(&json!({"resultCode": "0000"})).is_ok());
    assert_eq!(
        assert_checkin_payload(&json!({"result_code": "0002", "message": "token invalid"}))
            .unwrap_err(),
        "签到接口失败: token invalid"
    );
    assert_eq!(
        assert_checkin_payload(&json!({
            "result_code": "e1", "display_msg": "显示", "message": "msg", "debug_msg": "dbg", "result_desc": "desc"
        }))
        .unwrap_err(),
        "签到接口失败: 显示"
    );
    assert_eq!(
        assert_checkin_payload(&json!({"resultCode": "e2", "debug_msg": "dbg"})).unwrap_err(),
        "签到接口失败: dbg"
    );
    assert_eq!(
        assert_checkin_payload(&json!({"result_code": "e3"})).unwrap_err(),
        "签到接口失败: e3"
    );
    assert_eq!(
        assert_checkin_payload(&json!({})).unwrap_err(),
        "签到接口失败: unknown"
    );
}

// ---------------------------------------------------------------- schedule

#[test]
fn schedule_helpers_match_node() {
    let offset = nio_core::SHANGHAI_OFFSET_MS;
    let (day_start, _) = nio_core::day_bounds_from_key("2026-06-01", offset).unwrap();
    let at_8 = day_start + 8 * 3600 * 1000;
    let at_10 = day_start + 10 * 3600 * 1000;

    assert_eq!(local_day_key(day_start - 1), "2026-05-31");
    assert_eq!(local_day_key(day_start), "2026-06-01");
    // 2026-05-31T16:30Z is 2026-06-01 00:30 in Shanghai.
    assert_eq!(local_day_key(1_780_245_000_000), "2026-06-01");

    let fixed = env(&[]);
    assert_eq!(
        checkin_slot_for(at_8, &fixed),
        day_start + CHECKIN_HOUR * 3600 * 1000
    );
    assert_eq!(
        ms_until_next_checkin_wake(&temp_root("wake"), at_8, &fixed),
        3600 * 1000
    );
    assert!(!should_run_checkin_now(&temp_root("due"), at_8, &fixed));
    assert!(should_run_checkin_now(&temp_root("due2"), at_10, &fixed));

    // Random slot is stable per day and within 09:00–22:00.
    let random = env(&[("NIO_CHECKIN_RANDOM", "1")]);
    let slot = checkin_slot_for(at_8, &random);
    let next = checkin_slot_for(at_10, &random);
    assert_eq!(slot, next);
    assert!(slot >= day_start + 9 * 3600 * 1000);
    assert!(slot < day_start + 22 * 3600 * 1000);
    assert_eq!(slot % 1000, 0);
    let (next_day_start, _) = nio_core::day_bounds_from_key("2026-06-02", offset).unwrap();
    let next_slot = checkin_slot_for(next_day_start + 3600 * 1000, &random);
    assert!(next_slot >= next_day_start + 9 * 3600 * 1000);
    assert!(next_slot < next_day_start + 22 * 3600 * 1000);

    // confirmedToday: checkin.json with run_day, or meta fallback when run_day missing.
    let root = temp_root("confirmed");
    assert!(!confirmed_today(&root, at_10));
    std::fs::write(
        root.join("checkin.json"),
        json!({"checked_in": true, "run_day": "2026-06-01"}).to_string(),
    )
    .unwrap();
    assert!(confirmed_today(&root, at_10));
    assert!(!confirmed_today(&root, day_start + 25 * 3600 * 1000));
    std::fs::write(
        root.join("checkin.json"),
        json!({"checked_in": false}).to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("last-fetch-checkin.json"),
        json!({"ok": true, "run_day": "2026-06-01"}).to_string(),
    )
    .unwrap();
    assert!(!confirmed_today(&root, at_10));
    std::fs::write(
        root.join("checkin.json"),
        json!({"checked_in": true}).to_string(),
    )
    .unwrap();
    assert!(confirmed_today(&root, at_10));

    // Wake timing honours retryAt, max attempts and next-day slot.
    let root = temp_root("retry");
    let retry_at = at_10 + 600_000;
    std::fs::write(
        root.join("last-fetch-checkin.json"),
        json!({"ok": false, "run_day": "2026-06-01", "attempts": 1, "nextRetryAt": retry_at})
            .to_string(),
    )
    .unwrap();
    assert_eq!(ms_until_next_checkin_wake(&root, at_10, &fixed), 600_000);
    assert_eq!(
        next_checkin_slot(&root, at_10, &fixed),
        day_start + CHECKIN_HOUR * 3600 * 1000
    );

    std::fs::write(
        root.join("last-fetch-checkin.json"),
        json!({"ok": false, "run_day": "2026-06-01", "attempts": 4}).to_string(),
    )
    .unwrap();
    assert_eq!(
        next_checkin_slot(&root, at_10, &fixed),
        next_day_start + CHECKIN_HOUR * 3600 * 1000
    );
    assert_eq!(
        ms_until_next_checkin_wake(&root, at_10, &fixed),
        next_day_start + CHECKIN_HOUR * 3600 * 1000 - at_10
    );

    // Queried meta (ok, no auto) pushes to tomorrow; NIO_CHECKIN_AUTO=1 stays today.
    std::fs::write(
        root.join("last-fetch-checkin.json"),
        json!({"ok": true, "run_day": "2026-06-01", "source": "checkin_api"}).to_string(),
    )
    .unwrap();
    assert_eq!(
        next_checkin_slot(&root, at_10, &fixed),
        next_day_start + CHECKIN_HOUR * 3600 * 1000
    );
    let auto = env(&[("NIO_CHECKIN_AUTO", "1")]);
    assert_eq!(
        next_checkin_slot(&root, at_10, &auto),
        day_start + CHECKIN_HOUR * 3600 * 1000
    );
    assert_eq!(CHECKIN_RETRY_COOLDOWN_MS, 300_000);
}

// ---------------------------------------------------------------- run / persistence

#[test]
fn env_token_fetch_persists_files_history_db_and_fetch_log() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("env-run");
        let now = 1_780_245_000_000i64;
        let transport = MockTransport::new(vec![http_body(
            200,
            json!({
                "result_code": "success",
                "server_time": 1700,
                "data": {"checked_in": true, "continuous_days": 12},
                "request_id": "req-9"
            })
            .to_string(),
        )]);
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut job = CheckinJob::new(
            data.clone(),
            data.clone(),
            data.clone(),
            env(&[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")]),
            None,
            now,
        );
        job.submit = false;

        let outcome = run_checkin_job_with(&job, &transport).await.unwrap();
        assert!(outcome.checked_in);
        assert_eq!(outcome.continuous_days, 12);
        assert_eq!(outcome.source, "checkin_api");

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].url.as_str(), DEFAULT_CHECKIN_URL);
        assert_eq!(
            requests[0].headers["Authorization"],
            "Bearer tok_checkin_1234567890"
        );

        let checkin = read_json(&data.join("checkin.json"));
        assert_eq!(checkin["checked_in"], true);
        assert_eq!(checkin["continuous_days"], 12);
        assert_eq!(checkin["run_day"], "2026-06-01");
        assert_eq!(checkin["source"], "checkin_api");
        assert_eq!(checkin["server_time"], 1700);
        assert_eq!(checkin["request_id"], "req-9");

        let meta = read_json(&data.join("last-fetch-checkin.json"));
        assert_eq!(meta["ok"], true);
        assert_eq!(meta["run_day"], "2026-06-01");
        assert_eq!(meta["source"], "checkin_api");
        assert_eq!(meta["error"], Value::Null);

        let history = read_json(&data.join("checkin-history.json"));
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["day"], "2026-06-01");
        assert_eq!(history[0]["checked_in"], true);
        assert_eq!(history[0]["continuous_days"], 12);

        let slots = read_json(&data.join("auth-slots.json"));
        assert_eq!(slots["checkin"]["ok"], true);
        assert_eq!(slots["checkin"]["kind"], Value::Null);

        let store = Store::open_data_dir(&data).unwrap();
        let rows = store.read_checkin_history(None, 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].day, "2026-06-01");
        assert!(rows[0].checked_in);
        assert_eq!(rows[0].continuous_days, 12);

        let entries = read_json(&data.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["slot"], "checkin");
        assert_eq!(entries[0]["level"], "success");
        assert_eq!(entries[0]["message"], "今日已签到 · 连续 12 天");
        assert_eq!(entries[0]["detail"], Value::Null);
        assert!(!entries[0].to_string().contains("tok_checkin"));
        drop(_guard);
    });
}

#[test]
fn history_is_deduped_sorted_and_capped() {
    let root = temp_root("history-cap");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut history: Vec<Value> = (0..(HISTORY_LIMIT + 5))
        .map(|idx| {
            let day = format!("2024-{:02}-{:02}", (idx / 28) % 12 + 1, idx % 28 + 1);
            json!({"day": day, "checked_in": false, "continuous_days": idx as i64, "source": "x", "at": 1})
        })
        .collect();
    history.push(json!({"day": "2026-06-01", "checked_in": false, "continuous_days": 0, "source": "old", "at": 1}));
    std::fs::write(
        data.join("checkin-history.json"),
        Value::Array(history).to_string(),
    )
    .unwrap();
    let now = 1_780_245_000_000i64;
    let ok = persist_checkin_from_payload(
        &data,
        &data,
        None,
        &json!({"checked_in": true, "continuous_days": 3, "data": {"server_time": 55}}),
        "checkin_api",
        "2026-06-01",
        now,
    );
    assert!(ok);
    let saved = read_json(&data.join("checkin-history.json"));
    let list = saved.as_array().unwrap();
    assert_eq!(list.len(), HISTORY_LIMIT);
    assert_eq!(list.last().unwrap()["day"], "2026-06-01");
    assert_eq!(list.last().unwrap()["checked_in"], true);
    assert_eq!(list.last().unwrap()["source"], "checkin_api");
    assert_eq!(
        list.iter()
            .filter(|item| item["day"] == "2026-06-01")
            .count(),
        1
    );
    assert!(list
        .windows(2)
        .all(|pair| { pair[0]["day"].as_str().unwrap() <= pair[1]["day"].as_str().unwrap() }));
    let checkin = read_json(&data.join("checkin.json"));
    assert_eq!(checkin["server_time"], 55);
}

#[test]
fn api_error_records_failure_meta_kind_and_fetch_log() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("api-error");
        let now = 1_780_245_000_000i64;
        let transport = MockTransport::new(vec![http_body(
            200,
            json!({"result_code": "0002", "message": "token invalid"}).to_string(),
        )]);
        let job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
            now,
        );
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.message, "签到接口失败: token invalid");
        assert_eq!(err.slot_kind(), "auth");
        let data = root.join("data");
        let meta = read_json(&data.join("last-fetch-checkin.json"));
        assert_eq!(meta["ok"], false);
        assert_eq!(meta["attempts"], 1);
        assert_eq!(meta["run_day"], "2026-06-01");
        assert_eq!(meta["error"], "签到接口失败: token invalid");
        assert_eq!(meta["nextRetryAt"], now + CHECKIN_RETRY_COOLDOWN_MS);
        assert_eq!(meta["pending"], false);
        let slots = read_json(&data.join("auth-slots.json"));
        assert_eq!(slots["checkin"]["ok"], false);
        assert_eq!(slots["checkin"]["kind"], "auth");
        assert!(!data.join("checkin.json").exists());
        let entries = read_json(&data.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["slot"], "checkin");
        assert_eq!(entries[0]["level"], "error");
        assert_eq!(entries[0]["message"], "签到接口失败: token invalid");
        drop(_guard);
    });
}

#[test]
fn pending_cooldown_blocks_submit_until_retry_window() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("cooldown");
        let now = 1_780_245_000_000i64;
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("last-fetch-checkin.json"),
            json!({"ok": false, "run_day": "2026-06-01", "attempts": 1, "pending": true, "nextRetryAt": now + 600_000})
                .to_string(),
        )
        .unwrap();
        let transport = MockTransport::new(vec![http_body(
            200,
            ok_payload(false, 2, json!({})),
        )]);
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
            now,
        );
        job.submit = true;
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.message, "上次提交待确认，请稍后再试");
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
        let meta = read_json(&data.join("last-fetch-checkin.json"));
        assert_eq!(meta["pending"], true);
        assert_eq!(meta["attempts"], 1);
        let store = Store::open_data_dir(&data).unwrap();
        assert!(store.read_checkin_history(None, 10).unwrap().is_empty());
        drop(_guard);
    });
}

#[test]
fn submit_posts_form_and_confirms_via_repeat_checkin() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("submit");
        let now = 1_780_245_000_000i64;
        let transport = MockTransport::new(vec![
            http_body(200, ok_payload(false, 4, json!({}))),
            http_body(200, json!({"result_code": "repeat_checkin"}).to_string()),
        ]);
        let mut job = env_job(
            &root,
            &[
                ("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890"),
                (
                    "NIO_CHECKIN_API_URL",
                    "https://example.test/checkin?event=checkin",
                ),
            ],
            now,
        );
        job.submit = true;
        let outcome = run_checkin_job_with(&job, &transport).await.unwrap();
        assert!(outcome.checked_in);
        assert_eq!(outcome.source, "checkin_submit");

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].url.host_str(), Some("example.test"));
        assert_eq!(requests[1].method, "POST");
        assert_eq!(requests[1].url.path(), "/moat/10086/c/award_cn/checkin");
        let query: Vec<(String, String)> = requests[1].url.query_pairs().into_owned().collect();
        assert!(query.contains(&("app_id".into(), "10086".into())));
        assert!(query.contains(&("timestamp".into(), (now / 1000).to_string())));
        assert_eq!(requests[1].body.as_deref(), Some("event=checkin"));
        assert_eq!(
            requests[1].headers["Content-Type"],
            "application/x-www-form-urlencoded"
        );
        assert_eq!(
            requests[1].headers["Authorization"],
            "Bearer tok_checkin_1234567890"
        );
        assert!(requests[1].headers["User-Agent"].starts_with("Mozilla/5.0"));

        let checkin = read_json(&root.join("data").join("checkin.json"));
        assert_eq!(checkin["checked_in"], true);
        assert_eq!(checkin["source"], "checkin_submit");
        let meta = read_json(&root.join("data").join("last-fetch-checkin.json"));
        assert_eq!(meta["ok"], true);
        assert_eq!(meta["source"], "checkin_submit");
        assert_eq!(
            SUBMIT_URL,
            "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin"
        );
        drop(_guard);
    });
}

#[test]
fn submit_requires_server_confirmation_and_falls_back_to_get() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("submit-unconfirmed");
        let now = 1_780_245_000_000i64;
        let transport = MockTransport::new(vec![
            http_body(200, ok_payload(false, 1, json!({}))),
            http_body(
                200,
                json!({"result_code": "credit_limit_reached"}).to_string(),
            ),
            http_body(200, ok_payload(false, 1, json!({}))),
        ]);
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
            now,
        );
        job.submit = true;
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.message, "签到已提交，服务端尚未确认");
        assert_eq!(transport.requests.lock().unwrap().len(), 3);
        let meta = read_json(&root.join("data").join("last-fetch-checkin.json"));
        assert_eq!(meta["ok"], false);
        assert_eq!(meta["pending"], true);
        assert_eq!(meta["attempts"], 1);
        assert_eq!(meta["source"], "checkin_submit");
        drop(_guard);
    });
}

#[test]
fn run_checkin_if_due_requires_slot_login_and_logs_errors() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let start = nio_core::day_bounds_from_key("2026-06-01", nio_core::SHANGHAI_OFFSET_MS)
            .unwrap()
            .0;
        // Before 09:00 nothing runs.
        let root = temp_root("if-due");
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
            start + 8 * 3600 * 1000,
        );
        assert!(!run_checkin_if_due(job.clone()).await);
        // At 10:00 with no login it does not run either.
        job.now = start + 10 * 3600 * 1000;
        job.env = env(&[]);
        assert!(!run_checkin_if_due(job.clone()).await);
        drop(_guard);
    });
}

// ---------------------------------------------------------------- session auth

#[test]
fn active_session_uses_login_token_retries_after_renewal_and_scopes_files() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("session");
        let now = 1_767_225_600_000i64;
        let profile_dir = root.join("profiles").join("profile-1");
        let data_dir = profile_dir.join("vehicle-1");
        let db_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&db_dir).unwrap();

        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
            ),
            http_body(200, ok_payload(true, 30, json!({}))),
        ]);
        let mut job = CheckinJob::new(
            profile_dir.clone(),
            data_dir.clone(),
            db_dir.clone(),
            env(&[("NIO_CHECKIN_ACCESS_TOKEN", "tok_env_should_be_ignored")]),
            Some("profile-1".to_string()),
            now,
        );
        job.login = Some(session_login(None));
        let renew_calls = Arc::new(AtomicUsize::new(0));
        let counter = renew_calls.clone();
        job.renew = Some(RenewHook::new(move |prior| {
            let counter = counter.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                assert_eq!(prior.token, "tok_session_old_1234567890");
                Some(WebLogin {
                    token: "tok_session_new_1234567890".into(),
                    expires_at: None,
                    user_id: "user-1".into(),
                    partition: None,
                })
            })
        }));
        let outcome = run_checkin_job_with(&job, &transport).await.unwrap();
        assert!(outcome.checked_in);
        assert_eq!(outcome.continuous_days, 30);
        assert_eq!(renew_calls.load(Ordering::SeqCst), 1);

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].url.as_str(), DEFAULT_CHECKIN_URL);
        assert_eq!(
            requests[0].headers["Authorization"],
            "Bearer tok_session_old_1234567890"
        );
        assert_eq!(
            requests[1].headers["Authorization"],
            "Bearer tok_session_new_1234567890"
        );
        assert_eq!(requests[0].headers["User-Agent"], DEFAULT_USER_AGENT);
        assert!(!requests[0]
            .headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case("cookie")));

        // Account-scoped files live in profiles/<profile>; auth-slots in the vehicle dir.
        assert_eq!(
            read_json(&profile_dir.join("checkin.json"))["checked_in"],
            true
        );
        assert_eq!(
            read_json(&profile_dir.join("last-fetch-checkin.json"))["ok"],
            true
        );
        assert_eq!(
            read_json(&profile_dir.join("checkin-history.json"))
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            read_json(&data_dir.join("auth-slots.json"))["checkin"]["ok"],
            true
        );
        assert!(!data_dir.join("checkin.json").exists());

        let store = Store::open_data_dir(&db_dir).unwrap();
        let rows = store.read_checkin_history(Some("profile-1"), 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].continuous_days, 30);
        drop(_guard);
    });
}

#[test]
fn active_session_without_login_fails_auth_and_makes_no_request() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("session-no-login");
        let profile_dir = root.join("profiles").join("profile-1");
        let data_dir = profile_dir.join("vehicle-1");
        std::fs::create_dir_all(&data_dir).unwrap();
        let transport = MockTransport::new(vec![]);
        let job = CheckinJob::new(
            profile_dir,
            data_dir,
            root.join("data"),
            env(&[]),
            Some("profile-1".to_string()),
            100,
        );
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.message, "请先登录蔚来账号");
        assert_eq!(err.slot_kind(), "auth");
        assert!(transport.requests.lock().unwrap().is_empty());
        drop(_guard);
    });
}

// ---------------------------------------------------------------- single-flight

#[test]
fn single_flight_coalesces_concurrent_checkin_runs() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let guard = rt.block_on(test_lock().lock());
    rt.block_on(async move {
        let root = temp_root("flight");
        let mut job = env_job(
            &root,
            &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
            100,
        );
        // Point the env-mode URL at an unreachable loopback port so the run fails fast and
        // deterministically while still exercising the shared flight slot.
        job.env.insert(
            "NIO_CHECKIN_API_URL".into(),
            "http://127.0.0.1:9/checkin".into(),
        );
        let job_b = job.clone();
        let (first, second) = tokio::join!(run_checkin_once(job.clone()), run_checkin_once(job_b));
        assert_eq!(first.unwrap_err().message, second.unwrap_err().message);
        // Forced submit waits for the flight and re-checks confirmedToday.
        std::fs::write(
            root.join("data").join("checkin.json"),
            json!({"checked_in": true, "run_day": local_day_key(nio_mated::checkin::now_ms())})
                .to_string(),
        )
        .unwrap();
        let ok = run_checkin_force(job, true).await;
        assert!(ok.is_ok());
        drop(guard);
    });
}

// ---------------------------------------------------------------- HTTP routes

struct WsFixture {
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
    let _ = root;
    WsFixture { base, ws }
}

async fn post_with_headers(
    ws: &DaemonWorkspace,
    path: &str,
    headers: Vec<(String, String)>,
) -> (u16, Value) {
    let res = ws
        .serve(WorkspaceRequest {
            method: "POST".into(),
            path: path.into(),
            query: String::new(),
            headers,
            body: Vec::new(),
            scope: None,
        })
        .await;
    let value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
    (res.status, value)
}

#[test]
fn checkin_routes_run_the_checkin() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let (checkin_base, checkin_reqs, checkin_handle) = spawn_server(1, |_, _| {
            (200, ok_payload(true, 6, json!({})))
        })
        .await;
        let env_content = format!(
            "NIO_CHECKIN_ACCESS_TOKEN=tok_checkin_1234567890\nNIO_CHECKIN_API_URL={checkin_base}/checkin?event=checkin\n"
        );
        let f = ws_fixture(&env_content);

        let (status, body) = post_with_headers(&f.ws, "/trigger/checkin", vec![]).await;
        assert_eq!(status, 200);
        assert_eq!(body["ok"], true);
        assert_eq!(body["target"], "checkin");
        assert!(body["at"].as_i64().unwrap() > 0);

        // Already confirmed today: /api/fetch-checkin returns ok without hitting the API again.
        let (status, body) = post_with_headers(&f.ws, "/api/fetch-checkin", vec![]).await;
        assert_eq!(status, 200);
        assert_eq!(body["ok"], true);
        assert_eq!(body["target"], "checkin");

        checkin_handle.await.unwrap();
        assert_eq!(checkin_reqs.lock().unwrap().len(), 1);
        assert_eq!(read_json(&f.base.join("checkin.json"))["checked_in"], true);
        assert_eq!(read_json(&f.base.join("last-fetch-checkin.json"))["ok"], true);
        let entries = read_json(&f.base.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["slot"], "checkin");
        assert_eq!(entries[0]["level"], "success");
        drop(f);
        drop(_guard);
    });
}

#[test]
fn checkin_route_reports_error_shape_and_meta() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let (error_base, _, error_handle) = spawn_server(1, |_, request| {
            assert!(request_line(request).starts_with("GET /checkin"));
            (
                200,
                json!({"result_code": "0002", "message": "token expired"}).to_string(),
            )
        })
        .await;
        let env_content = format!(
            "NIO_CHECKIN_ACCESS_TOKEN=tok_checkin_1234567890\nNIO_CHECKIN_API_URL={error_base}/checkin?event=checkin\n"
        );
        let f = ws_fixture(&env_content);
        let (status, body) = post_with_headers(&f.ws, "/trigger/checkin", vec![]).await;
        error_handle.await.unwrap();
        assert_eq!(status, 500);
        assert_eq!(body["ok"], false);
        assert_eq!(body["target"], "checkin");
        assert_eq!(body["error"], "签到接口失败: token expired");
        assert_eq!(read_json(&f.base.join("last-fetch-checkin.json"))["ok"], false);
        assert_eq!(read_json(&f.base.join("auth-slots.json"))["checkin"]["kind"], "auth");
        assert!(!f.base.join("checkin.json").exists());
        drop(f);
        drop(_guard);
    });
}

// ---------------------------------------------------------------- auth failure parity

#[test]
fn active_session_failed_renewal_reports_node_auth_errors() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("session-auth");
        let profile_dir = root.join("profiles").join("profile-1");
        let data_dir = profile_dir.join("vehicle-1");
        let db_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&db_dir).unwrap();
        let now = 1_767_225_600_000i64;

        // HTTP 401 with a failed renewal keeps Node's NioAuthError message and auth slot kind.
        let transport = MockTransport::new(vec![http_body(401, "{}".to_string())]);
        let mut job = CheckinJob::new(
            profile_dir.clone(),
            data_dir.clone(),
            db_dir.clone(),
            env(&[]),
            Some("profile-1".to_string()),
            now,
        );
        job.login = Some(session_login(None));
        let renew_calls = Arc::new(AtomicUsize::new(0));
        let counter = renew_calls.clone();
        job.renew = Some(RenewHook::new(move |_prior| {
            let counter = counter.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                None
            })
        }));
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.kind, "auth");
        assert_eq!(err.slot_kind(), "auth");
        assert_eq!(err.message, "蔚来会话失效（HTTP 401）");
        assert_eq!(renew_calls.load(Ordering::SeqCst), 1);
        assert_eq!(transport.requests.lock().unwrap().len(), 1);
        assert_eq!(
            read_json(&data_dir.join("auth-slots.json"))["checkin"]["kind"],
            "auth"
        );
        let meta = read_json(&profile_dir.join("last-fetch-checkin.json"));
        assert_eq!(meta["ok"], false);
        assert_eq!(meta["error"], "蔚来会话失效（HTTP 401）");
        assert!(!profile_dir.join("checkin.json").exists());

        // HTTP 200 with result_code 0002 / 用户名不能为空 is also an auth failure.
        let transport = MockTransport::new(vec![http_body(
            200,
            json!({"resultCode": "0002", "resultMsg": "用户名不能为空"}).to_string(),
        )]);
        let mut job = CheckinJob::new(
            profile_dir.clone(),
            data_dir.clone(),
            db_dir.clone(),
            env(&[]),
            Some("profile-1".to_string()),
            now,
        );
        job.login = Some(session_login(None));
        job.renew = Some(RenewHook::new(|_prior| Box::pin(async move { None })));
        let err = run_checkin_job_with(&job, &transport).await.unwrap_err();
        assert_eq!(err.kind, "auth");
        assert_eq!(err.slot_kind(), "auth");
        assert_eq!(err.message, "蔚来会话失效（HTTP 200 · 0002）");
        drop(_guard);
    });
}

// ---------------------------------------------------------------- vehicle widget persistence

#[test]
fn vehicle_widget_persist_only_updates_meta_history_when_confirmed() {
    // A widget snapshot is ignored while any check-in runs, so keep the other tests out.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let root = temp_root("widget-persist");
    let data = root.join("data");
    let db_dir = root.join("db");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&db_dir).unwrap();
    let now = nio_mated::checkin::now_ms();
    let day = local_day_key(now);

    // Unconfirmed widget snapshot only refreshes checkin.json.
    assert!(persist_checkin_from_payload(
        &data,
        &db_dir,
        None,
        &json!({"checked_in": false, "continuous_days": 2}),
        "vehicle_widget",
        &day,
        now,
    ));
    assert_eq!(read_json(&data.join("checkin.json"))["checked_in"], false);
    assert!(!data.join("last-fetch-checkin.json").exists());
    assert!(!data.join("checkin-history.json").exists());

    // Confirmed widget snapshot writes meta/history/database.
    assert!(persist_checkin_from_payload(
        &data,
        &db_dir,
        None,
        &json!({"checked_in": true, "continuous_days": 3}),
        "vehicle_widget",
        &day,
        now,
    ));
    assert_eq!(read_json(&data.join("last-fetch-checkin.json"))["ok"], true);
    assert_eq!(
        read_json(&data.join("checkin-history.json"))
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let store = Store::open_data_dir(&db_dir).unwrap();
    assert_eq!(store.read_checkin_history(None, 10).unwrap().len(), 1);

    // Once today is confirmed, another widget snapshot is ignored.
    assert!(!persist_checkin_from_payload(
        &data,
        &db_dir,
        None,
        &json!({"checked_in": true, "continuous_days": 3}),
        "vehicle_widget",
        &day,
        now,
    ));
}

// ---------------------------------------------------------------- scoped route

#[test]
fn checkin_route_with_scope_uses_scoped_dirs_and_requires_login() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let f = ws_fixture("");
        let scope = WorkspaceScope {
            profile: "profile-9".into(),
            vehicle_id: Some("vehicle-9".into()),
            cars: vec![],
            login: None,
            ..Default::default()
        };
        let res =
            f.ws.serve(WorkspaceRequest {
                method: "POST".into(),
                path: "/api/fetch-checkin".into(),
                query: String::new(),
                headers: vec![("X-NIO-Checkin".into(), "submit".into())],
                body: Vec::new(),
                scope: Some(scope),
            })
            .await;
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(res.status, 500);
        assert_eq!(body["ok"], false);
        assert_eq!(body["target"], "checkin");
        assert_eq!(body["error"], "请先登录蔚来账号");
        // Account files live in profiles/<profile>, auth-slots in the vehicle dir.
        let profile_dir = f.base.parent().unwrap().join("profiles/profile-9");
        assert_eq!(
            read_json(&profile_dir.join("last-fetch-checkin.json"))["ok"],
            false
        );
        assert_eq!(
            read_json(&profile_dir.join("vehicle-9/auth-slots.json"))["checkin"]["kind"],
            "auth"
        );
        assert!(!profile_dir.join("checkin.json").exists());
        assert!(!f.base.join("last-fetch-checkin.json").exists());
        drop(f);
        drop(_guard);
    });
}

// ---------------------------------------------------------------- NIO Radio

fn radio_job(root: &Path, now: i64) -> CheckinJob {
    env_job(
        root,
        &[("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890")],
        now,
    )
}

fn radio_task(
    task_id: &str,
    completed: bool,
    received: bool,
    prize_type: &str,
    award_name: Option<&str>,
) -> Value {
    let mut award = json!({
        "check_day": "2026-12-23",
        "award_id": format!("a-{task_id}"),
        "prize_type": prize_type,
        "award_type": "normal_prize",
    });
    if let Some(name) = award_name {
        award["award_name"] = json!(name);
    }
    json!({
        "event": "listen",
        "task_detail": {
            "task_id": task_id,
            "completed": completed,
            "received": received,
            "award": award,
        }
    })
}

#[test]
fn parse_radio_checkin_and_rewards_match_node() {
    let status = parse_radio_checkin(&json!({
        "result_code": "success",
        "data": {"checked_in": false, "tip": "立即签到", "credit": 0, "stats": {"event": "listen", "continuous_days": 3}}
    }));
    assert!(!status.checked_in);
    assert_eq!(status.continuous_days, 3);
    assert_eq!(status.credit, 0);
    assert_eq!(status.tip.as_deref(), Some("立即签到"));

    let rewards = parse_radio_rewards(&json!({
        "result_code": "success",
        "data": {
            "tasks": [
                radio_task("t-1", true, false, "credit", Some("7天奖励")),
                radio_task("t-2", true, true, "credit", None),
                radio_task("t-3", false, false, "credit", None),
                radio_task("t-4", true, false, "mall", None),
            ]
        }
    }));
    let flags: Vec<(&str, bool)> = rewards
        .iter()
        .map(|reward| (reward.task_id.as_str(), reward.claimable))
        .collect();
    assert_eq!(
        flags,
        vec![
            ("t-1", true),
            ("t-2", false),
            ("t-3", false),
            ("t-4", false)
        ]
    );
    assert_eq!(rewards[0].award_name, "7天奖励");
    assert!(parse_radio_rewards(&json!({"data": {}})).is_empty());
}

#[test]
fn radio_checkin_signs_in_and_claims_finished_rewards() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("radio-run");
        let job = radio_job(&root, 1_780_245_000_000);
        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": false, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"tasks": [
                    radio_task("t-1", true, false, "credit", Some("7天奖励")),
                    radio_task("t-4", true, false, "mall", None),
                ]}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": true}).to_string(),
            ),
        ]);
        let result = run_radio_checkin_with(&transport, &job, true).await.unwrap();
        assert!(result.checked_in);
        assert!(!result.already_checked_in);
        assert_eq!(result.continuous_days, 1);
        assert_eq!(result.claimed, vec!["7天奖励".to_string()]);
        assert!(result.errors.is_empty());

        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 5);
        assert_eq!(
            requests[0].url.as_str(),
            format!("{GATEWAY}/c/award_cn/checkin?event=listen")
        );
        assert_eq!(requests[0].method, "GET");
        assert_eq!(
            requests[0].headers["Authorization"],
            "Bearer tok_checkin_1234567890"
        );
        assert_eq!(
            requests[1].url.as_str(),
            format!("{GATEWAY}/c/award_cn/checkin")
        );
        assert_eq!(requests[1].method, "POST");
        assert_eq!(requests[1].body.as_deref(), Some("event=listen"));
        assert_eq!(
            requests[1].headers["Content-Type"],
            "application/x-www-form-urlencoded"
        );
        assert_eq!(
            requests[3].url.as_str(),
            format!("{GATEWAY}/c/task_cn/home?module_id=114&event=listen")
        );
        assert_eq!(
            requests[4].url.as_str(),
            format!("{GATEWAY}/c/task_cn/award/receive")
        );
        let claim_body: Value = serde_json::from_str(requests[4].body.as_deref().unwrap()).unwrap();
        assert_eq!(
            claim_body,
            json!({"task_id": "t-1", "event": "listen", "check_day": "2026-12-23"})
        );
        assert_eq!(requests[4].headers["Content-Type"], "application/json");
        drop(_guard);
    });
}

#[test]
fn radio_checkin_skips_posts_when_already_signed_and_collects_failures() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("radio-skip");
        let job = radio_job(&root, 1_780_245_000_000);

        // Already signed in: no POST at all.
        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"tasks": []}}).to_string(),
            ),
        ]);
        let result = run_radio_checkin_with(&transport, &job, true).await.unwrap();
        assert!(result.checked_in);
        assert!(result.already_checked_in);
        assert!(result.claimed.is_empty());
        assert!(result.errors.is_empty());
        assert!(transport
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|req| req.method == "GET"));

        // Rejected submit surfaces the server message and skips reward claims.
        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": false}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "system_is_busy", "message": "系统繁忙"}).to_string(),
            ),
        ]);
        let err = run_radio_checkin_with(&transport, &job, true)
            .await
            .unwrap_err();
        assert_eq!(err.message, "收听签到失败: 系统繁忙");
        assert_eq!(transport.requests.lock().unwrap().len(), 2);

        // A failed reward claim is collected without aborting the run.
        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": false, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"tasks": [
                    radio_task("t-1", true, false, "credit", Some("7天奖励")),
                ]}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "prize_stock_error", "message": "奖品正在发放中"}).to_string(),
            ),
        ]);
        let result = run_radio_checkin_with(&transport, &job, true).await.unwrap();
        assert!(result.claimed.is_empty());
        assert_eq!(result.errors, vec!["领取 7天奖励 失败: 奖品正在发放中"]);
        drop(_guard);
    });
}

#[test]
fn radio_step_logs_fetch_log_and_sends_webhook_notifications() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        let root = temp_root("radio-step");
        let db_dir = root.join("data");
        std::fs::create_dir_all(&db_dir).unwrap();
        let (hook_url, hooks, hook_handle) =
            spawn_server(2, |_, _| (200, r#"{"ok":true}"#.to_string())).await;
        let now = 1_780_245_000_000;
        let mut job = radio_job(&root, now);
        // One of several accounts, so the message says which.
        job.account = Some("家人".into());
        job.env.insert("NIO_NOTIFY_WEBHOOK".into(), format!("{hook_url}/hook"));
        let transport = MockTransport::new(vec![
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": false, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"checked_in": true, "stats": {"continuous_days": 1}}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": {"tasks": [
                    radio_task("t-1", true, false, "credit", Some("7天奖励")),
                ]}}).to_string(),
            ),
            http_body(
                200,
                json!({"result_code": "success", "data": true}).to_string(),
            ),
        ]);
        let result = run_radio_step_with(&transport, &job, now).await.unwrap();
        assert_eq!(result.claimed, vec!["7天奖励".to_string()]);
        tokio::time::timeout(std::time::Duration::from_secs(5), hook_handle)
            .await
            .expect("webhook notifications should arrive")
            .unwrap();

        let entries = read_json(&db_dir.join("fetch-log.json"));
        let entries = entries.as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["slot"], "checkin");
        assert_eq!(entries[0]["level"], "success");
        assert_eq!(
            entries[0]["message"],
            "NIO Radio 收听签到 · 签到成功 · 连续 1 天 · 领取 7天奖励"
        );
        let hook_requests = hooks.lock().unwrap().clone();
        assert_eq!(hook_requests.len(), 2);
        assert!(hook_requests
            .iter()
            .any(|req| req.contains(r#""title":"家人 · NIO Radio 收听签到成功""#)
                && req.contains(r#""body":"连续 1 天""#)
                && req.contains(r#""tag":"checkin""#)));
        assert!(hook_requests
            .iter()
            .any(|req| req.contains(r#""title":"家人 · NIO Radio 奖励已领取""#)
                && req.contains(r#""body":"7天奖励""#)));

        // Successful webhooks are recorded in SQLite.
        let store = Store::open_data_dir(&db_dir).unwrap();
        for _ in 0..100 {
            if store.analytics_summary("default").unwrap().notifications >= 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(store.analytics_summary("default").unwrap().notifications, 2);
        drop(_guard);
    });
}

#[test]
fn failed_radio_checkin_is_tried_again_the_same_day() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        let root = temp_root("radio-retry");
        let hour = 3600 * 1000;
        let (day_start, _) =
            nio_core::day_bounds_from_key("2026-06-01", nio_core::SHANGHAI_OFFSET_MS).unwrap();
        let at_10 = day_start + 10 * hour;
        let mut job = radio_job(&root, at_10);
        for key in ["NIO_CHECKIN_AUTO", "NIO_RADIO_CHECKIN_AUTO"] {
            job.env.insert(key.into(), "1".into());
        }
        let due = |at: i64| should_run_checkin_now(&job.account_dir, at, &job.env);
        // The App check-in went through.
        persist_checkin_from_payload(
            &job.account_dir,
            &job.db_dir,
            None,
            &json!({"checked_in": true, "continuous_days": 3}),
            "checkin_api",
            "2026-06-01",
            at_10,
        );

        // So did its card.
        std::fs::write(
            job.account_dir.join("last-fetch-sign-card.json"),
            json!({"ok": true, "run_day": "2026-06-01"}).to_string(),
        )
        .unwrap();

        // The Radio one did not: it comes up again after a pause, not at once.
        let down = MockTransport::new(vec![http_body(502, "{}".into())]);
        assert!(run_radio_step_with(&down, &job, at_10).await.is_none());
        assert!(!due(at_10 + 60_000));
        assert!(due(at_10 + CHECKIN_RETRY_COOLDOWN_MS));
        // Also when NIO stays down for hours.
        let mut at = at_10;
        while at < day_start + 20 * hour {
            at += hour;
            assert!(due(at));
            let down = MockTransport::new(vec![http_body(502, "{}".into())]);
            assert!(run_radio_step_with(&down, &job, at).await.is_none());
        }

        // Once it went through, the rest of the day is quiet and tomorrow is due as usual.
        let signed = json!({"result_code": "success", "data": {"checked_in": true}}).to_string();
        let none = json!({"result_code": "success", "data": {"tasks": []}}).to_string();
        let up = MockTransport::new(vec![http_body(200, signed), http_body(200, none)]);
        assert!(run_radio_step_with(&up, &job, at + hour).await.is_some());
        assert!(!due(day_start + 24 * hour - 1));
        assert!(due(day_start + 33 * hour));
    });
}

// ---------------------------------------------------------------- tries of the day

/// Answers what is queued and cannot be reached after that.
struct Unplugged(MockTransport);

impl Transport for Unplugged {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let sent = self.0.send(request).await;
        sent.map_err(|_| {
            "连不上 gateway-front-external.nio.com，请检查运行 NIO Mate 的设备能否上网".into()
        })
    }
}

fn unplugged(answers: Vec<HttpResponse>) -> Unplugged {
    Unplugged(MockTransport::new(answers))
}

const HOUR: i64 = 3600 * 1000;

fn auto_job(root: &Path, now: i64) -> CheckinJob {
    let settings = [
        ("NIO_CHECKIN_ACCESS_TOKEN", "tok_checkin_1234567890"),
        ("NIO_CHECKIN_AUTO", "1"),
    ];
    let mut job = env_job(root, &settings, now);
    job.submit = true;
    job
}

#[tokio::test]
async fn clicks_that_failed_leave_the_automatic_check_in_its_tries() {
    let _guard = test_lock().lock().await;
    let root = temp_root("clicks");
    let mut job = auto_job(&root, nio_mated::checkin::now_ms());
    let url = "http://127.0.0.1:1/checkin";
    job.env.insert("NIO_CHECKIN_API_URL".into(), url.into());
    for _ in 0..5 {
        let error = run_checkin_force(job.clone(), true).await.unwrap_err();
        assert!(error.message.starts_with("连不上 127.0.0.1，"));
    }
    let now = nio_mated::checkin::now_ms();
    assert_eq!(
        next_checkin_slot(&job.account_dir, now, &job.env),
        checkin_slot_for(now, &job.env),
        "the check-in of today is still to come"
    );
    // The page says what went wrong all the same.
    let meta = read_json(&job.account_dir.join("last-fetch-checkin.json"));
    assert_eq!(meta["ok"], false);
    assert!(meta["error"].as_str().unwrap().contains("127.0.0.1"));
}

#[tokio::test]
async fn an_outage_uses_up_no_tries_and_a_refusal_does() {
    let (day_start, _) =
        nio_core::day_bounds_from_key("2026-06-01", nio_core::SHANGHAI_OFFSET_MS).unwrap();
    let root = temp_root("outage");
    let mut job = auto_job(&root, day_start + 9 * HOUR);
    let due = |job: &CheckinJob, at| should_run_checkin_now(&job.account_dir, at, &job.env);
    // Offline from nine until the evening: asked again every half an hour.
    while job.now < day_start + 20 * HOUR {
        assert!(due(&job, job.now), "{}", job.now - day_start);
        run_checkin_job_with(&job, &unplugged(vec![]))
            .await
            .unwrap_err();
        assert!(!due(&job, job.now + HOUR / 2 - 1));
        job.now += HOUR / 2;
    }
    let signed = MockTransport::new(vec![http_body(200, ok_payload(true, 5, json!({})))]);
    assert!(
        run_checkin_job_with(&job, &signed)
            .await
            .unwrap()
            .checked_in
    );

    // NIO refuses: four tries and no more today.
    let mut job = auto_job(&temp_root("refused"), day_start + 9 * HOUR);
    let mut tries = 0;
    while job.now < day_start + 24 * HOUR {
        if due(&job, job.now) {
            let refused = MockTransport::new(vec![http_body(500, "{}".into())]);
            run_checkin_job_with(&job, &refused).await.unwrap_err();
            tries += 1;
        }
        job.now += 5 * 60_000;
    }
    assert_eq!(tries, 4);
}

#[tokio::test]
async fn a_check_in_lost_on_the_way_is_looked_up_before_it_is_sent_again() {
    let (day_start, _) =
        nio_core::day_bounds_from_key("2026-06-01", nio_core::SHANGHAI_OFFSET_MS).unwrap();
    let root = temp_root("lost");
    let mut job = auto_job(&root, day_start + 9 * HOUR);
    let open = || http_body(200, ok_payload(false, 4, json!({})));
    let sent = |transport: &MockTransport| {
        let requests = transport.requests.lock().unwrap();
        requests.iter().filter(|r| r.method == "POST").count()
    };
    // Not done yet, and the connection breaks while it is submitted.
    let broken = unplugged(vec![open()]);
    run_checkin_job_with(&job, &broken).await.unwrap_err();
    assert_eq!(sent(&broken.0), 1);

    // A click right after that only looks.
    job.now += 60_000;
    let online = MockTransport::new(vec![open()]);
    run_checkin_job_with(&job, &online).await.unwrap_err();
    assert_eq!(sent(&online), 0);

    // It had arrived.
    job.now = day_start + 9 * HOUR + HOUR / 2;
    assert!(should_run_checkin_now(&job.account_dir, job.now, &job.env));
    let online = MockTransport::new(vec![http_body(200, ok_payload(true, 5, json!({})))]);
    assert!(
        run_checkin_job_with(&job, &online)
            .await
            .unwrap()
            .checked_in
    );
    assert_eq!(sent(&online), 0);
}

#[tokio::test]
async fn an_outage_uses_up_no_tries_of_the_card_either() {
    let (day_start, _) =
        nio_core::day_bounds_from_key("2026-06-01", nio_core::SHANGHAI_OFFSET_MS).unwrap();
    let root = temp_root("card-outage");
    let mut job = auto_job(&root, day_start + 9 * HOUR);
    let (dir, signed) = (
        &job.account_dir,
        json!({"checked_in": true, "continuous_days": 3}),
    );
    persist_checkin_from_payload(
        dir,
        dir,
        None,
        &signed,
        "checkin_api",
        "2026-06-01",
        job.now,
    );
    while job.now < day_start + 20 * HOUR {
        assert!(should_run_checkin_now(&job.account_dir, job.now, &job.env));
        run_card_step_with(&unplugged(vec![]), &job, job.now).await;
        job.now += HOUR / 2;
    }
}

// ---------------------------------------------------------------- card of the day

fn card_data(data: Value) -> HttpResponse {
    http_body(
        200,
        json!({"result_code": "success", "data": data}).to_string(),
    )
}

#[test]
fn the_card_of_the_day_is_fetched_once_after_the_check_in() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        let root = temp_root("sign-card");
        let hour = 3600 * 1000;
        let (day_start, _) =
            nio_core::day_bounds_from_key("2026-06-02", nio_core::SHANGHAI_OFFSET_MS).unwrap();
        let at_10 = day_start + 10 * hour;
        let mut job = radio_job(&root, at_10);
        job.env.insert("NIO_CHECKIN_AUTO".into(), "1".into());
        let due = |at: i64| should_run_checkin_now(&job.account_dir, at, &job.env);
        let requests = |transport: &MockTransport| {
            let sent = transport.requests.lock().unwrap();
            let line = |r: &HttpRequest| {
                let path = r.url.as_str().strip_prefix(SIGN_CARD_GATEWAY).unwrap();
                format!("{} {path} {}", r.method, r.body.as_deref().unwrap_or("-"))
            };
            sent.iter().map(line).collect::<Vec<_>>()
        };

        // Not checked in yet: nothing is asked for.
        let quiet = MockTransport::new(vec![]);
        run_card_step_with(&quiet, &job, at_10).await;
        assert!(quiet.requests.lock().unwrap().is_empty());

        persist_checkin_from_payload(
            &job.account_dir,
            &job.db_dir,
            None,
            &json!({"checked_in": true, "continuous_days": 13}),
            "checkin_submit",
            "2026-06-02",
            at_10,
        );
        assert!(due(at_10));

        // NIO is down. The check-in stays done and only the card comes up again.
        let down = MockTransport::new(vec![
            http_body(502, "{}".into()),
            http_body(502, "{}".into()),
        ]);
        run_card_step_with(&down, &job, at_10).await;
        assert!(confirmed_today(&job.account_dir, at_10));
        assert!(!due(at_10 + 60_000));
        let again = at_10 + CHECKIN_RETRY_COOLDOWN_MS;
        assert!(due(again));

        // Yesterday's card was left behind as well. A day without a check-in is not touched.
        let config = json!({"common": {"moc_id": "77"}}).to_string();
        let up = MockTransport::new(vec![
            card_data(json!(config)),
            card_data(json!({"calender": [
                {"date_str": "2026-05-31", "display_status": "re_signable"},
                {"date_str": "2026-06-01", "display_status": "card_claimable"},
                {"date_str": "2026-06-02", "display_status": "card_claimable", "is_today": true},
                {"date_str": "2026-06-03", "display_status": "future"},
            ]})),
            card_data(json!({"status": "issued", "card": {"slogan": "昨天的卡"}})),
            card_data(json!({"status": "issued", "card": {"slogan": "今天的卡"}})),
            card_data(Value::Null),
        ]);
        run_card_step_with(&up, &job, again).await;
        let sent = requests(&up);
        assert_eq!(sent[1], "GET /n/c/award/v2/square?moc_id=77 -");
        let card = "/n/a/gameplay/v1/moc/checkin_activity/card";
        assert_eq!(
            sent[2..],
            [
                format!("POST {card}/claim {}", r#"{"date_str":"2026-06-01"}"#),
                format!("POST {card}/claim {}", r#"{"date_str":"2026-06-02"}"#),
                format!("POST {card}/ack {}", r#"{"date_str":"2026-06-02"}"#),
            ]
        );
        let log = read_json(&job.data_dir.join("fetch-log.json"));
        let told = |text: &str| {
            let entries = log.as_array().unwrap().iter();
            entries.filter(|e| e["message"] == text).count()
        };
        assert_eq!(told("日签卡已领取 · 昨天的卡、今天的卡"), 1);
        assert_eq!(told("已告诉蔚来今天的日签卡看过了"), 1);

        // The rest of the day is quiet, also when the check-in is asked for by hand.
        assert!(!due(day_start + 24 * hour - 1));
        let quiet = MockTransport::new(vec![]);
        run_card_step_with(&quiet, &job, again + hour).await;
        assert!(quiet.requests.lock().unwrap().is_empty());
        assert!(due(day_start + 33 * hour));
    });
}

#[test]
fn a_card_that_cannot_be_fetched_is_not_asked_for_all_day() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        let hour = 3600 * 1000;
        let (day_start, _) =
            nio_core::day_bounds_from_key("2026-06-02", nio_core::SHANGHAI_OFFSET_MS).unwrap();
        let at_10 = day_start + 10 * hour;
        let checked_in = |tag: &str| {
            let mut job = radio_job(&temp_root(tag), at_10);
            job.env.insert("NIO_CHECKIN_AUTO".into(), "1".into());
            let payload = json!({"checked_in": true, "continuous_days": 1});
            let (dir, db, day) = (&job.account_dir, &job.db_dir, "2026-06-02");
            persist_checkin_from_payload(dir, db, None, &payload, "checkin_api", day, at_10);
            job
        };
        let page = |status: &str| {
            let day = json!({"date_str": "2026-06-02", "display_status": status});
            MockTransport::new(vec![
                card_data(json!({"common": {"moc_id": "77"}})),
                card_data(json!({"calender": [day]})),
                http_body(200, json!({"result_code": "server_error"}).to_string()),
            ])
        };

        let job = checked_in("sign-card-refused");
        let due = |at: i64| should_run_checkin_now(&job.account_dir, at, &job.env);
        for turn in 0..4 {
            let at = at_10 + turn * hour;
            assert!(due(at));
            run_card_step_with(&page("card_claimable"), &job, at).await;
        }
        assert!(!due(day_start + 24 * hour - 1));

        // NIO gives no card for that day: nothing to try again.
        let job = checked_in("sign-card-none");
        run_card_step_with(&page("signed_no_card"), &job, at_10).await;
        assert!(!should_run_checkin_now(
            &job.account_dir,
            at_10 + hour,
            &job.env
        ));
        assert!(!job.data_dir.join("fetch-log.json").exists());
    });
}

/// NIO hands the card out by itself, so usually only its pop-up is left. How that went is told.
#[test]
fn a_card_that_arrived_by_itself_is_marked_as_seen() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    rt.block_on(async {
        let hour = 3600 * 1000;
        let (day_start, _) =
            nio_core::day_bounds_from_key("2026-06-02", nio_core::SHANGHAI_OFFSET_MS).unwrap();
        let at_10 = day_start + 10 * hour;
        let refused = || http_body(200, json!({"result_code": "server_error"}).to_string());
        let cases = [
            (
                "marked",
                true,
                card_data(Value::Null),
                "success",
                "已告诉蔚来今天的日签卡看过了",
            ),
            (
                "not-marked",
                true,
                refused(),
                "error",
                "没能告诉蔚来今天的日签卡看过了，APP 里可能还会弹出：日签卡接口失败: server_error",
            ),
            (
                "seen",
                false,
                refused(),
                "success",
                "今天的日签卡已送达，不用再收下",
            ),
        ];
        for (tag, popup, answer, level, message) in cases {
            let mut job = radio_job(&temp_root(&format!("sign-card-{tag}")), at_10);
            job.env.insert("NIO_CHECKIN_AUTO".into(), "1".into());
            let payload = json!({"checked_in": true, "continuous_days": 1});
            let (dir, db, day) = (&job.account_dir, &job.db_dir, "2026-06-02");
            persist_checkin_from_payload(dir, db, None, &payload, "checkin_api", day, at_10);
            let card = json!({"date_str": day, "display_status": "signed_with_card"});
            let page = MockTransport::new(vec![
                card_data(json!({"common": {"moc_id": "77"}})),
                card_data(json!({"calender": [card], "today_card_popup": popup})),
                answer,
            ]);
            run_card_step_with(&page, &job, at_10).await;
            // Asked for once at most, and only while the app still has the card to show.
            let sent = page.requests.lock().unwrap().len();
            assert_eq!(sent, if popup { 3 } else { 2 }, "{tag}");
            let log = read_json(&job.data_dir.join("fetch-log.json"));
            let entries = log.as_array().unwrap();
            assert_eq!(entries.len(), 1, "{tag}");
            assert_eq!(entries[0]["level"], level, "{tag}");
            assert_eq!(entries[0]["message"], message, "{tag}");
            // The card is in the collection in any case: nothing to try again today.
            let end = day_start + 24 * hour - 1;
            assert!(
                !should_run_checkin_now(&job.account_dir, end, &job.env),
                "{tag}"
            );
        }
    });
}

/// Checked in on the phone after the query of the day: only the welfare check has seen it.
#[test]
fn a_check_in_by_hand_brings_the_card_as_well() {
    let root = temp_root("sign-card-by-hand");
    let (day_start, _) =
        nio_core::day_bounds_from_key("2026-06-02", nio_core::SHANGHAI_OFFSET_MS).unwrap();
    let at = |hours: i64| day_start + hours * 3600 * 1000;
    let mut job = radio_job(&root, at(9));
    let payload = json!({"checked_in": false, "continuous_days": 1});
    let (dir, db, day) = (&job.account_dir, &job.db_dir, "2026-06-02");
    persist_checkin_from_payload(dir, db, None, &payload, "checkin_api", day, at(9));
    let due = |job: &CheckinJob| should_run_checkin_now(&job.account_dir, at(11), &job.env);
    job.env.insert("NIO_WELFARE_AUTO_DAILY".into(), "1".into());
    assert!(!due(&job));
    let seen = |checked: bool| {
        let snapshot = json!({"ok": true, "at": at(10), "checkin": {"checkedIn": checked, "continuousDays": 2}});
        let file = job.account_dir.join("welfare.json");
        std::fs::write(file, json!({ "snapshot": snapshot }).to_string()).unwrap();
    };
    seen(false);
    assert!(!due(&job));
    seen(true);
    assert!(due(&job), "the card is there now");
    job.env.remove("NIO_WELFARE_AUTO_DAILY");
    assert!(!due(&job), "nobody asked for it");
    std::fs::remove_dir_all(root).unwrap();
}
