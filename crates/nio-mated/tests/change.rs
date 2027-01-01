use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest};
use nio_auth::{SavedLogin, WebLogin};
use nio_fetch::{HttpRequest, HttpResponse, Transport};
use nio_mated::change::{
    assert_change_payload, build_change_url, build_change_url_with_paging, build_cursor_page_url,
    change_auth_tokens, change_headers, extract_orders_from_payload, ledger_from_change_response,
    ledger_sync_label, ledger_to_change_response, merge_orders_into_ledger, run_change_job,
    run_change_job_with, run_change_once, uses_cursor_sync, uses_ledger_backfill, ChangeAccount,
    ChangeJob, OrderLedger, OrderLedgerState, RenewHook, ALL_ORDER_TYPES, BACKFILL_PAGE_GAP_MS,
    CURSOR_MAX_PAGES,
};
use nio_mated::workspace::{triggers, DaemonWorkspace};
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const SERVICE_ORDER_PATH: &str =
    "/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder";

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nio-change-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn order(no: &str, create_time: i64, status: &str) -> Value {
    json!({
        "orderNo": no,
        "createTime": create_time,
        "orderStatus": status,
        "orderStatusName": status,
        "paymentStatus": "paid",
        "priceCash": 30.5,
        "payDesc": "wechat",
        "resourceAddress": "station-1",
    })
}

fn page(orders: &[Value], has_more: bool, cursor: Option<(&str, &str)>) -> String {
    let mut result = serde_json::Map::new();
    result.insert("data".into(), json!(orders));
    result.insert("hasMore".into(), json!(has_more));
    if let Some((time, id)) = cursor {
        result.insert("lastCursorCreateTime".into(), json!(time));
        result.insert("lastCursorId".into(), json!(id));
    }
    json!({
        "resultCode": "0000",
        "resultDesc": "success",
        "resultData": Value::Object(result),
    })
    .to_string()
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

fn request_line(request: &str) -> &str {
    request.lines().next().unwrap_or("")
}

fn request_body(request: &str) -> &str {
    request
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or("")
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

fn service_url(base: &str) -> String {
    format!("{base}{SERVICE_ORDER_PATH}?sign=abc")
}

fn cursor_job(root: &Path, base: &str) -> ChangeJob {
    let files = root.join("data");
    let db = files.clone();
    let mut job = ChangeJob::new(
        db,
        files,
        env(&[
            ("NIO_CHANGE_API_MODE", "cursor"),
            ("NIO_CHANGE_API_URL", &service_url(base)),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ]),
        None,
        1_767_225_600_000,
    );
    job.cursor_page_gap_ms = 0;
    job
}

// ---------------------------------------------------------------- env / URL builders

#[test]
fn cursor_url_defaults_and_explicit_override_match_node() {
    let default_url = build_cursor_page_url(&BTreeMap::new(), false, 0, None, None).unwrap();
    assert_eq!(
        default_url.host_str(),
        Some("gateway-front-external.nio.com")
    );
    assert_eq!(default_url.path(), SERVICE_ORDER_PATH);
    let pairs: BTreeMap<String, String> = default_url.query_pairs().into_owned().collect();
    assert_eq!(pairs["hash_type"], "sha256");
    assert_eq!(pairs["lang"], "zh");
    assert_eq!(pairs["region"], "US");
    assert_eq!(pairs["tz_offset"], "28800");
    assert_eq!(pairs["nioAppVersion"], "6.9.0");
    assert_eq!(pairs["appVersion"], "5.31.0");
    assert_eq!(pairs["orderConfVersion"], "5.31.0");
    assert_eq!(pairs["app_ver"], "6.9.0");
    assert_eq!(pairs["inProgressStatus"], "false");
    assert_eq!(pairs["pagination_method"], "2");
    assert_eq!(pairs["offset"], "0");
    assert_eq!(pairs["limit"], "10");
    assert!(!pairs.contains_key("lastCursorCreateTime"));
    assert!(!pairs.contains_key("orderTypes"));

    // Non-session explicit serviceOrder URL keeps its own host/params, drops paging keys.
    let explicit = env(&[(
        "NIO_CHANGE_API_URL",
        "http://127.0.0.1:9/serviceOrder/getTabOrder?sign=abc&offset=99&limit=200&lastCursorCreateTime=x&lastCursorId=y&orderTypes=pe_shaman&lang=fr",
    )]);
    let url =
        build_cursor_page_url(&explicit, false, 20, Some("1700000000000"), Some("55")).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let pairs: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(pairs["sign"], "abc");
    assert_eq!(pairs["lang"], "fr");
    assert_eq!(pairs["offset"], "20");
    assert_eq!(pairs["limit"], "10");
    assert_eq!(pairs["lastCursorCreateTime"], "1700000000000");
    assert_eq!(pairs["lastCursorId"], "55");
    assert_eq!(pairs["hash_type"], "sha256");
    assert_eq!(pairs["region"], "US");
    assert!(!pairs.contains_key("orderTypes"));

    // Active session always uses the App endpoint.
    let url = build_cursor_page_url(&explicit, true, 0, None, None).unwrap();
    assert_eq!(url.host_str(), Some("gateway-front-external.nio.com"));

    // Explicit URL without serviceOrder path is ignored for cursor sync.
    let other = env(&[("NIO_CHANGE_API_URL", "http://127.0.0.1:9/other")]);
    let url = build_cursor_page_url(&other, false, 0, None, None).unwrap();
    assert_eq!(url.host_str(), Some("gateway-front-external.nio.com"));
}

#[test]
fn params_raw_and_backfill_modes_match_node() {
    let cursor_default = BTreeMap::new();
    assert!(uses_cursor_sync(&cursor_default, false));
    assert!(!uses_ledger_backfill(&cursor_default, false));
    assert!(uses_cursor_sync(&cursor_default, true));

    let mut params_env = env(&[
        ("NIO_CHANGE_API_MODE", "params"),
        ("NIO_CHANGE_LANG", "ja"),
        ("NIO_CHANGE_LIMIT", "77"),
    ]);
    assert!(!uses_cursor_sync(&params_env, false));
    assert!(uses_ledger_backfill(&params_env, false));
    let url = build_change_url_with_paging(&params_env, 50, 10);
    assert!(url.starts_with(&format!(
        "https://gateway-front-external.nio.com{SERVICE_ORDER_PATH}?"
    )));
    assert!(url.contains("hash_type=sha256"));
    assert!(url.contains("lang=ja"));
    assert!(url.contains("offset=50"));
    assert!(url.contains("limit=10"));
    assert!(url.contains(&format!("orderTypes={}", ALL_ORDER_TYPES.join(","))));
    assert!(url.contains("pagination_method=2"));
    assert!(url.contains("inProgressStatus=false"));
    assert_eq!(
        build_change_url(&params_env).unwrap(),
        build_change_url_with_paging(&params_env, 0, 77)
    );

    params_env.insert(
        "NIO_CHANGE_API_URL".into(),
        "https://example.test/orders".into(),
    );
    assert_eq!(
        build_change_url(&params_env).unwrap(),
        "https://example.test/orders"
    );

    let mut raw_env = env(&[
        ("NIO_CHANGE_API_MODE", "raw"),
        ("NIO_CHANGE_API_URL", "https://example.test/raw"),
    ]);
    assert!(!uses_cursor_sync(&raw_env, false));
    assert!(!uses_ledger_backfill(&raw_env, false));
    assert_eq!(
        build_change_url(&raw_env).unwrap(),
        "https://example.test/raw"
    );
    raw_env.remove("NIO_CHANGE_API_URL");
    assert!(build_change_url(&raw_env).is_err());

    // Legacy mode with explicit URL and no hash type skips backfill; hash type enables it.
    let legacy = env(&[
        ("NIO_CHANGE_API_MODE", "legacy"),
        ("NIO_CHANGE_API_URL", "https://example.test/legacy"),
    ]);
    assert!(!uses_cursor_sync(&legacy, false));
    assert!(!uses_ledger_backfill(&legacy, false));
    let legacy_hash = env(&[
        ("NIO_CHANGE_API_MODE", "legacy"),
        ("NIO_CHANGE_API_URL", "https://example.test/legacy"),
        ("NIO_CHANGE_HASH_TYPE", "sha256"),
    ]);
    assert!(uses_ledger_backfill(&legacy_hash, false));
    let legacy_no_url = env(&[("NIO_CHANGE_API_MODE", "legacy")]);
    assert!(uses_ledger_backfill(&legacy_no_url, false));
}

#[test]
fn tokens_and_headers_follow_env_parity() {
    let change_first = env(&[
        ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ("NIO_ACCESS_TOKEN", "Bearer tok_change_1234567890abcdef"),
        ("NIO_VEHICLE_ACCESS_TOKEN", "tok_vehicle_1234567890abcdef"),
    ]);
    assert_eq!(
        change_auth_tokens(&change_first).unwrap(),
        vec![
            "Bearer tok_change_1234567890abcdef",
            "Bearer tok_vehicle_1234567890abcdef"
        ]
    );
    let vehicle_only = env(&[("NIO_VEHICLE_ACCESS_TOKEN", "tok_vehicle_1234567890abcdef")]);
    assert_eq!(
        change_auth_tokens(&vehicle_only).unwrap(),
        vec!["Bearer tok_vehicle_1234567890abcdef"]
    );
    assert!(change_auth_tokens(&BTreeMap::new()).unwrap().is_empty());

    let headers = change_headers(&change_first, false, Some("Bearer tok_x")).unwrap();
    assert_eq!(headers["Content-Type"], "application/json");
    assert_eq!(headers["Accept"], "application/json, text/plain, */*");
    assert_eq!(
        headers["User-Agent"],
        "NextevCar/6.3.0 (com.do1.WeiLaiApp; build:2586; iOS 26.2.1)"
    );
    assert_eq!(headers["Authorization"], "Bearer tok_x");
    assert!(!headers.contains_key("mobileinfo"));
    assert!(!headers.contains_key("Cookie"));

    let session_headers = change_headers(&change_first, true, None).unwrap();
    assert!(!session_headers.contains_key("Authorization"));

    let mut custom = change_first.clone();
    custom.insert("NIO_CHANGE_MOBILEINFO".into(), "mobile-info".into());
    custom.insert("NIO_CHANGE_COOKIE".into(), "a=b".into());
    custom.insert(
        "NIO_CHANGE_API_HEADERS".into(),
        r#"{"X-Test":"ok","Authorization":"Bearer custom"}"#.into(),
    );
    let headers = change_headers(&custom, false, Some("Bearer tok_x")).unwrap();
    assert_eq!(headers["mobileinfo"], "mobile-info");
    assert_eq!(headers["X-Test"], "ok");
    assert_eq!(headers["Authorization"], "Bearer custom");
    assert_eq!(headers["Cookie"], "a=b");
}

#[test]
fn payload_assertion_and_ledger_merge_dedupe_sort() {
    let payload = json!({
        "resultData": {
            "data": [order("A", 100, "done")],
            "hasMore": true,
            "lastCursorCreateTime": 123,
            "lastCursorId": "9"
        }
    });
    let extracted = extract_orders_from_payload(&payload);
    assert_eq!(extracted.orders.len(), 1);
    assert!(extracted.has_more);
    assert_eq!(extracted.cursor_time.as_deref(), Some("123"));
    assert_eq!(extracted.cursor_id.as_deref(), Some("9"));

    assert!(assert_change_payload(&json!({"resultCode": "0000"}), 200).is_ok());
    assert!(assert_change_payload(&json!({"result_code": "success"}), 200).is_ok());
    let auth_error = assert_change_payload(
        &json!({"resultCode": "0002", "resultMsg": "token invalid"}),
        200,
    )
    .unwrap_err();
    assert_eq!(auth_error.kind, nio_fetch::NioErrorKind::Auth);

    let mut ledger: OrderLedger = BTreeMap::new();
    let fetched = vec![
        order("A", 100, "old"),
        order("B", 200, "done"),
        json!({"createTime": 1}),
    ];
    let merged = merge_orders_into_ledger(&ledger, &fetched);
    assert!(merged.changed);
    assert_eq!(merged.ledger.len(), 2);
    ledger = merged.ledger;

    let merged = merge_orders_into_ledger(&ledger, &fetched);
    assert!(!merged.changed);
    assert_eq!(merged.ledger, ledger);

    let mut updated = order("A", 100, "new");
    updated["note"] = json!("ignored-by-signature");
    let merged = merge_orders_into_ledger(&ledger, &[updated]);
    assert!(merged.changed);
    assert_eq!(merged.ledger["A"]["orderStatus"], "new");
    ledger = merged.ledger;

    let merged = merge_orders_into_ledger(&ledger, &[order("C", 300, "done")]);
    assert!(merged.changed);
    assert_eq!(merged.ledger.len(), 3);
    ledger = merged.ledger;

    let response = ledger_to_change_response(&ledger, 999);
    assert_eq!(response["resultCode"], "0000");
    assert_eq!(response["resultDesc"], "success");
    assert_eq!(response["resultData"]["hasMore"], false);
    assert_eq!(response["resultData"]["total"], 3);
    assert_eq!(response["serviceTime"], 999);
    let order_nos: Vec<&str> = response["resultData"]["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["orderNo"].as_str().unwrap())
        .collect();
    assert_eq!(order_nos, vec!["C", "B", "A"]);

    let from_response = ledger_from_change_response(&response);
    assert_eq!(from_response.len(), 3);
    assert_eq!(from_response["A"]["orderStatus"], "new");

    let incomplete = OrderLedgerState {
        backfill_complete: false,
        backfill_offset: 50,
        last_backfill_at: None,
        ..Default::default()
    };
    assert_eq!(
        ledger_sync_label(&incomplete, 12),
        "历史回填中 · 已 12 条 · offset 50"
    );
    let complete = OrderLedgerState {
        backfill_complete: true,
        ..incomplete
    };
    assert_eq!(ledger_sync_label(&complete, 12), "账本 12 条 · 已同步全量");
}

// ---------------------------------------------------------------- cursor pagination

#[tokio::test]
async fn cursor_pagination_fetches_all_pages_and_persists_ledger() {
    let root = temp_root("cursor");
    let (base, captured, handle) = spawn_server(2, |idx, _| {
        if idx == 0 {
            (
                200,
                page(
                    &[order("o1", 100, "done"), order("o2", 200, "done")],
                    true,
                    Some(("1000", "c2")),
                ),
            )
        } else {
            (
                200,
                page(&[order("o3", 300, "done")], false, Some(("900", "c3"))),
            )
        }
    })
    .await;
    let job = cursor_job(&root, &base);
    let now = job.now;
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 2);
    assert_eq!(outcome.fetched, 3);
    assert_eq!(outcome.total, 3);
    assert_eq!(outcome.orders_recorded, 3);
    assert!(!outcome.throttled);

    let requests = captured.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(request_line(&requests[0])
        .starts_with("POST /moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder?"));
    assert!(requests[0].contains("sign=abc"));
    assert!(requests[0].contains("limit=10"));
    assert!(requests[0].contains("offset=0"));
    assert!(!requests[0].contains("lastCursorCreateTime"));
    assert!(request_line(&requests[1]).contains("limit=10"));
    assert!(request_line(&requests[1]).contains("lastCursorCreateTime=1000"));
    assert!(request_line(&requests[1]).contains("lastCursorId=c2"));
    assert!(request_line(&requests[1]).contains("offset=2"));
    assert!(requests[0]
        .to_ascii_lowercase()
        .contains("authorization: bearer tok_change_1234567890abcdef"));

    let files = root.join("data");
    let ledger = read_json(&files.join("change-ledger.json"));
    assert_eq!(ledger.as_object().unwrap().len(), 3);
    assert!(ledger.get("o1").is_some());
    assert!(ledger.get("o3").is_some());

    let change = read_json(&files.join("change.json"));
    assert_eq!(change["resultCode"], "0000");
    assert_eq!(change["resultData"]["total"], 3);
    assert_eq!(change["resultData"]["hasMore"], false);
    assert_eq!(change["serviceTime"], now);
    let order_nos: Vec<&str> = change["resultData"]["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["orderNo"].as_str().unwrap())
        .collect();
    assert_eq!(order_nos, vec!["o3", "o2", "o1"]);

    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], true);
    assert_eq!(state["backfillOffset"], 0);
    assert_eq!(state["lastBackfillAt"], now);

    let meta = read_json(&files.join("last-fetch-change.json"));
    assert_eq!(meta["ok"], true);
    assert_eq!(meta["at"], now);
    assert_eq!(meta["error"], Value::Null);
    assert_eq!(meta["errorKind"], Value::Null);

    let slots = read_json(&files.join("auth-slots.json"));
    assert_eq!(slots["change"]["ok"], true);
    assert_eq!(slots["change"]["kind"], Value::Null);
    assert_eq!(slots["change"]["at"], now);
    assert!(files.join("nio-mate.db").exists());
    std::fs::remove_dir_all(&root).unwrap();
}

fn seed_ledger(files: &Path, state: Value, orders: &[Value]) {
    std::fs::create_dir_all(files).unwrap();
    let mut ledger = serde_json::Map::new();
    for item in orders {
        ledger.insert(item["orderNo"].as_str().unwrap().to_string(), item.clone());
    }
    std::fs::write(
        files.join("change-ledger.json"),
        Value::Object(ledger).to_string(),
    )
    .unwrap();
    std::fs::write(files.join("change-ledger-state.json"), state.to_string()).unwrap();
}

/// NIO compresses the order list for any client that offers to accept it.
#[tokio::test]
async fn orders_sync_from_a_server_that_compresses_when_offered() {
    let root = temp_root("compressed");
    let (base, _, handle) = spawn_server(1, |_, request| {
        let offered = request.lines().any(|line| {
            let line = line.to_ascii_lowercase();
            line.starts_with("accept-encoding:")
                && ["gzip", "deflate", "br", "zstd"]
                    .iter()
                    .any(|name| line.contains(name))
        });
        let body = if offered {
            "\u{1f}compressed".to_string()
        } else {
            page(&[order("o1", 100, "done")], false, None)
        };
        (200, body)
    })
    .await;
    let outcome = run_change_job(cursor_job(&root, &base)).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.orders_recorded, 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn cursor_incremental_stops_on_unchanged_page() {
    let root = temp_root("incremental");
    let files = root.join("data");
    let now: i64 = 1_767_225_600_000;
    seed_ledger(
        &files,
        json!({"backfillComplete": true, "backfillOffset": 0, "lastBackfillAt": 1}),
        &[order("o1", 100, "done")],
    );
    let (base, captured, handle) = spawn_server(1, |_, _| {
        (
            200,
            page(&[order("o1", 100, "done")], true, Some(("1", "1"))),
        )
    })
    .await;
    let job = cursor_job(&root, &base);
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 1);
    assert_eq!(outcome.fetched, 1);
    assert_eq!(outcome.total, 1);
    assert_eq!(captured.lock().unwrap().len(), 1);
    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], true);
    assert_eq!(state["lastBackfillAt"], now);
    std::fs::remove_dir_all(&root).unwrap();
}

/// An order that is still open is looked for below newer ones, and only as far as it takes.
#[tokio::test]
async fn an_open_order_below_a_page_without_news_is_read_again() {
    let root = temp_root("open-orders");
    let now: i64 = 1_767_225_600_000;
    let at = |days: i64| now / 1000 - days * 86_400;
    let (newer, older) = (order("3", at(1), "已完成"), order("1", at(50), "已完成"));
    let visit = |status: &str| order("2", at(20), status);
    let forgotten = order("0", at(400), "待接单");
    let saved = [
        newer.clone(),
        visit("待接单"),
        older.clone(),
        forgotten.clone(),
    ];
    let state = json!({"backfillComplete": true, "backfillOffset": 0, "ownList": true});
    let answer = |orders: &[Value], cursor| http_body(200, page(orders, true, Some(cursor)));
    for brand in [nio_auth::Brand::Nio, nio_auth::Brand::Onvo] {
        let mut login = session_login(None);
        login.brand = brand;
        let mut job = session_job(&root.join(brand.as_str()), login, now);
        job.cursor_page_gap_ms = 0;
        seed_ledger(&job.files_dir, state.clone(), &saved);
        let mut pages = [
            vec![newer.clone()],
            vec![visit("服务已完成")],
            vec![older.clone()],
        ];
        for order in pages.iter_mut().flatten() {
            order["vehicleId"] = "vehicle-1".into();
        }
        let answers = pages.iter().zip([("3", "3"), ("2", "2"), ("1", "1")]);
        let answers = answers.map(|(orders, cursor)| answer(orders, cursor));
        let nio = MockTransport::new(answers.collect());
        let outcome = run_change_job_with(&job, &nio).await.unwrap();
        assert_eq!(outcome.pages, 3, "{brand:?}: the second page had news");
        let ledger = read_json(&job.files_dir.join("change-ledger.json"));
        assert_eq!(ledger["2"]["orderStatusName"], "服务已完成", "{brand:?}");
        assert_eq!(ledger["0"]["orderStatusName"], "待接单", "{brand:?}");
        // Now that it is over, one page is enough again.
        let nio = MockTransport::new(vec![answer(&pages[0], ("3", "3"))]);
        let outcome = run_change_job_with(&job, &nio).await.unwrap();
        assert_eq!(outcome.pages, 1, "{brand:?}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn cursor_stops_on_empty_page_and_duplicate_cursor() {
    // Empty orders with hasMore=true keeps the incomplete marker.
    let root = temp_root("empty");
    let (base, _, handle) =
        spawn_server(1, |_, _| (200, page(&[], true, Some(("123", "9"))))).await;
    let job = cursor_job(&root, &base);
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 1);
    assert_eq!(outcome.total, 0);
    let state = read_json(&root.join("data/change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], false);
    std::fs::remove_dir_all(&root).unwrap();

    // Repeating the same cursor stops instead of looping forever.
    let root = temp_root("dup-cursor");
    let (base, captured, handle) = spawn_server(2, |idx, _| {
        if idx == 0 {
            (
                200,
                page(&[order("o1", 100, "done")], true, Some(("t1", "i1"))),
            )
        } else {
            (
                200,
                page(&[order("o2", 200, "done")], true, Some(("t1", "i1"))),
            )
        }
    })
    .await;
    let job = cursor_job(&root, &base);
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 2);
    assert_eq!(outcome.total, 2);
    assert_eq!(captured.lock().unwrap().len(), 2);
    let state = read_json(&root.join("data/change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], false);
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn cursor_respects_max_pages_limit() {
    let root = temp_root("max-pages");
    let (base, captured, handle) = spawn_server(3, |idx, _| {
        let cursor = idx.to_string();
        (
            200,
            page(
                &[order(&format!("o{idx}"), 100 + idx as i64, "done")],
                true,
                Some((&cursor, &cursor)),
            ),
        )
    })
    .await;
    let mut job = cursor_job(&root, &base);
    job.max_cursor_pages = 3;
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 3);
    assert_eq!(outcome.fetched, 3);
    assert_eq!(outcome.total, 3);
    let requests = captured.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    assert!(!request_line(&requests[0]).contains("lastCursorId"));
    assert!(request_line(&requests[1]).contains("lastCursorId=0"));
    assert!(request_line(&requests[2]).contains("lastCursorId=1"));
    let state = read_json(&root.join("data/change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], false);
    assert_eq!(CURSOR_MAX_PAGES, 200);
    std::fs::remove_dir_all(&root).unwrap();
}

// ---------------------------------------------------------------- backfill / raw

#[tokio::test]
async fn throttled_backfill_persists_ledger_without_request() {
    let root = temp_root("throttled");
    let files = root.join("data");
    let now: i64 = 1_767_225_600_000;
    seed_ledger(
        &files,
        json!({
            "backfillComplete": false,
            "backfillOffset": 0,
            "lastBackfillAt": now - 1000
        }),
        &[order("o1", 100, "done")],
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let touched = Arc::new(AtomicBool::new(false));
    let touched_clone = touched.clone();
    let guard = tokio::spawn(async move {
        if tokio::time::timeout(Duration::from_millis(250), listener.accept())
            .await
            .is_ok()
        {
            touched_clone.store(true, Ordering::SeqCst);
        }
    });
    let job = ChangeJob::new(
        files.clone(),
        files.clone(),
        env(&[
            ("NIO_CHANGE_API_MODE", "params"),
            (
                "NIO_CHANGE_API_BASE",
                &format!("http://127.0.0.1:{}/", addr.port()),
            ),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ]),
        None,
        now,
    );
    let outcome = run_change_job(job).await.unwrap();
    guard.await.unwrap();
    assert!(outcome.throttled);
    assert_eq!(outcome.total, 1);
    assert_eq!(outcome.orders_recorded, 1);
    assert!(!touched.load(Ordering::SeqCst));

    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], false);
    assert_eq!(state["lastBackfillAt"], now - 1000);
    let change = read_json(&files.join("change.json"));
    assert_eq!(change["resultData"]["total"], 1);
    assert_eq!(read_json(&files.join("last-fetch-change.json"))["ok"], true);
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn backfill_fetches_next_page_and_completes_without_more() {
    let root = temp_root("backfill");
    let files = root.join("data");
    let now: i64 = 1_767_225_600_000;
    seed_ledger(
        &files,
        json!({"backfillComplete": false, "backfillOffset": 50, "lastBackfillAt": null}),
        &[],
    );
    let (base, captured, handle) = spawn_server(2, |idx, _| {
        if idx == 0 {
            (
                200,
                page(
                    &[order("o1", 100, "done"), order("o2", 200, "done")],
                    true,
                    Some(("100", "c")),
                ),
            )
        } else {
            (200, page(&[order("o3", 300, "done")], false, None))
        }
    })
    .await;
    let make_job = |now: i64| {
        ChangeJob::new(
            files.clone(),
            files.clone(),
            env(&[
                ("NIO_CHANGE_API_MODE", "params"),
                ("NIO_CHANGE_API_BASE", &base),
                ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
            ]),
            None,
            now,
        )
    };
    let outcome = run_change_job(make_job(now)).await.unwrap();
    assert_eq!(outcome.pages, 1);
    assert_eq!(outcome.fetched, 2);
    assert_eq!(outcome.total, 2);
    assert_eq!(outcome.orders_recorded, 2);
    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], false);
    assert_eq!(state["backfillOffset"], 52);
    assert_eq!(state["lastBackfillAt"], now);
    let first = request_line(&captured.lock().unwrap()[0]).to_string();
    assert!(first.starts_with("POST "));
    assert!(first.contains("offset=50"));
    assert!(first.contains("limit=50"));
    assert!(first.contains("orderTypes=pe_shaman,pe_shaman_change"));

    // Within the 10-minute gap the next tick only persists the throttled summary.
    let throttled = run_change_job(make_job(now + 1000)).await.unwrap();
    assert!(throttled.throttled);
    assert_eq!(captured.lock().unwrap().len(), 1);

    // After the gap the next page is fetched and completes the backfill.
    let completed = run_change_job(make_job(now + BACKFILL_PAGE_GAP_MS + 1))
        .await
        .unwrap();
    handle.await.unwrap();
    assert_eq!(completed.fetched, 1);
    assert_eq!(completed.total, 3);
    let second = request_line(&captured.lock().unwrap()[1]).to_string();
    assert!(second.contains("offset=52"));
    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], true);
    assert_eq!(state["backfillOffset"], 53);
    assert_eq!(state["lastBackfillAt"], now + BACKFILL_PAGE_GAP_MS + 1);
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn raw_mode_respects_method_url_and_body() {
    let root = temp_root("raw");
    let files = root.join("data");
    let (base, captured, handle) = spawn_server(2, |_, _| {
        (200, page(&[order("o1", 100, "done")], false, None))
    })
    .await;
    let url = format!("{base}/orders?tenant=a");
    let get_job = ChangeJob::new(
        files.clone(),
        files.clone(),
        env(&[
            ("NIO_CHANGE_API_MODE", "raw"),
            ("NIO_CHANGE_API_URL", &url),
            ("NIO_CHANGE_API_METHOD", "get"),
            ("NIO_CHANGE_API_BODY", r#"{"ignored":true}"#),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ]),
        None,
        111,
    );
    let outcome = run_change_job(get_job).await.unwrap();
    assert_eq!(outcome.pages, 1);
    assert_eq!(outcome.total, 1);
    assert_eq!(outcome.orders_recorded, 1);
    let post_job = ChangeJob::new(
        files.clone(),
        files.clone(),
        env(&[
            ("NIO_CHANGE_API_MODE", "raw"),
            ("NIO_CHANGE_API_URL", &url),
            ("NIO_CHANGE_API_BODY", r#"{"page":1}"#),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ]),
        None,
        222,
    );
    run_change_job(post_job).await.unwrap();
    handle.await.unwrap();
    let requests = captured.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert!(request_line(&requests[0]).starts_with("GET /orders?tenant=a "));
    assert_eq!(request_body(&requests[0]), "");
    assert!(request_line(&requests[1]).starts_with("POST /orders?tenant=a "));
    assert_eq!(request_body(&requests[1]), r#"{"page":1}"#);
    let state = read_json(&files.join("change-ledger-state.json"));
    assert_eq!(state["backfillComplete"], true);
    std::fs::remove_dir_all(&root).unwrap();
}

// ---------------------------------------------------------------- single-flight

fn flight_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

#[test]
fn concurrent_triggers_single_flight_one_request() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("single-flight");
        let (base, captured, handle) = spawn_server(1, |_, _| {
            std::thread::sleep(Duration::from_millis(250));
            (200, page(&[order("o1", 100, "done")], false, None))
        })
        .await;
        let job = cursor_job(&root, &base);
        let (first, second) = tokio::join!(run_change_once(job.clone()), run_change_once(job));
        handle.await.unwrap();
        let first = first.unwrap();
        let second = second.unwrap();
        assert_eq!(first, second);
        assert_eq!(first.total, 1);
        assert_eq!(captured.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    });
}

#[test]
fn two_accounts_at_the_same_time_each_get_their_own_orders() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("two-flights");
        let (base, captured, handle) = spawn_server(2, |_, _| {
            std::thread::sleep(Duration::from_millis(100));
            (200, page(&[order("o1", 100, "done")], false, None))
        })
        .await;
        let one = cursor_job(&root.join("one"), &base);
        let other = cursor_job(&root.join("other"), &base);
        let (first, second) = tokio::join!(run_change_once(one), run_change_once(other));
        let both = tokio::time::timeout(Duration::from_secs(5), handle).await;
        assert!(both.is_ok(), "only one of them asked for its orders");
        assert_eq!((first.unwrap().total, second.unwrap().total), (1, 1));
        assert_eq!(captured.lock().unwrap().len(), 2);
        std::fs::remove_dir_all(&root).unwrap();
    });
}

#[test]
fn concurrent_triggers_share_failure_outcome() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("single-flight-fail");
        let (base, captured, handle) = spawn_server(1, |_, _| {
            std::thread::sleep(Duration::from_millis(150));
            (
                200,
                json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
            )
        })
        .await;
        let job = cursor_job(&root, &base);
        let (first, second) = tokio::join!(run_change_once(job.clone()), run_change_once(job));
        handle.await.unwrap();
        assert!(first.is_err());
        assert_eq!(first, second);
        assert_eq!(captured.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(&root).unwrap();
    });
}

// ---------------------------------------------------------------- workspace routes

struct WsFixture {
    root: PathBuf,
    base: PathBuf,
    env_file: PathBuf,
    ws: DaemonWorkspace,
}

impl Drop for WsFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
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
        env_file.clone(),
        root.join("card-layout.json"),
        base.clone(),
    );
    WsFixture {
        root,
        base,
        env_file,
        ws,
    }
}

async fn post(ws: &DaemonWorkspace, path: &str) -> (u16, Value) {
    let res = ws
        .serve(WorkspaceRequest {
            method: "POST".into(),
            path: path.into(),
            query: String::new(),
            headers: vec![],
            body: Vec::new(),
            scope: None,
        })
        .await;
    let value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
    (res.status, value)
}

#[test]
fn trigger_and_api_fetch_change_run_the_change_fetch() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let (change_base, change_reqs, change_handle) = spawn_server(2, |_, _| {
            (
                200,
                page(&[order("o1", 100, "done"), order("o2", 200, "done")], false, None),
            )
        })
        .await;
        let env_content = format!(
            "NIO_CHANGE_API_MODE=raw\nNIO_CHANGE_API_URL={change_base}/orders\nNIO_CHANGE_ACCESS_TOKEN=tok_change_1234567890abcdef\n"
        );
        let f = ws_fixture(&env_content);

        let (status, body) = post(&f.ws, "/trigger/change").await;
        assert_eq!(status, 200);
        assert_eq!(body["ok"], true);
        assert_eq!(body["target"], "change");
        assert!(body["at"].as_i64().unwrap() > 0);

        let (status, body) = post(&f.ws, "/api/fetch-change").await;
        assert_eq!(status, 200);
        assert_eq!(body["target"], "change");

        change_handle.await.unwrap();
        assert_eq!(change_reqs.lock().unwrap().len(), 2);
        let logs = read_json(&f.base.join("fetch-log.json"));
        let logs = logs.as_array().unwrap();
        assert_eq!(logs.len(), 2);
        for entry in logs {
            assert_eq!(entry["slot"], "change");
            assert!(!entry["message"].as_str().unwrap().is_empty());
            assert!(entry["id"].as_str().is_some());
            assert!(entry["at"].as_i64().unwrap() > 0);
        }
        let ledger = read_json(&f.base.join("change-ledger.json"));
        assert_eq!(ledger.as_object().unwrap().len(), 2);
        assert_eq!(read_json(&f.base.join("last-fetch-change.json"))["ok"], true);
        assert!(f.env_file.exists());
        drop(f);
    });
}

#[test]
fn trigger_change_route_reports_error_shape_and_meta() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let (change_base, _, handle) = spawn_server(1, |_, _| {
            (
                200,
                json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
            )
        })
        .await;
        let env_content = format!(
            "NIO_CHANGE_API_MODE=raw\nNIO_CHANGE_API_URL={change_base}/orders\nNIO_CHANGE_ACCESS_TOKEN=tok_change_1234567890abcdef\n"
        );
        let f = ws_fixture(&env_content);
        let (status, body) = post(&f.ws, "/api/fetch-change").await;
        handle.await.unwrap();
        assert_eq!(status, 500);
        assert_eq!(body["ok"], false);
        assert_eq!(body["target"], "change");
        assert!(body["error"]
            .as_str()
            .unwrap()
            .contains("换电 Token 无效（token invalid）"));
        let meta = read_json(&f.base.join("last-fetch-change.json"));
        assert_eq!(meta["ok"], false);
        assert_eq!(meta["errorKind"], "auth");
        assert!(meta["error"].as_str().unwrap().contains("换电 Token 无效"));
        let slots = read_json(&f.base.join("auth-slots.json"));
        assert_eq!(slots["change"]["ok"], false);
        assert_eq!(slots["change"]["kind"], "auth");
        assert!(!f.base.join("change.json").exists());
        drop(f);
    });
}

// ---------------------------------------------------------------- session auth / parity fixes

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

fn session_job(root: &Path, login: SavedLogin, now: i64) -> ChangeJob {
    let files = root.join("data");
    let mut job = ChangeJob::new(
        files.clone(),
        files,
        env(&[
            ("NIO_CHANGE_API_MODE", "cursor"),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_env_should_be_ignored"),
        ]),
        Some(ChangeAccount {
            profile: "profile-1".into(),
            vehicle_id: "vehicle-1".into(),
        }),
        now,
    );
    job.cursor_page_gap_ms = 0;
    job.login = Some(login);
    job
}

#[tokio::test]
async fn active_session_change_sends_login_token_and_retries_after_renewal() {
    let root = temp_root("session-auth");
    let now = 1_767_225_600_000i64;
    let transport = MockTransport::new(vec![
        http_body(
            200,
            json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
        ),
        http_body(200, page(&[order("o1", 100, "done")], false, None)),
    ]);
    let mut job = session_job(&root, session_login(None), now);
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
    let outcome = run_change_job_with(&job, &transport).await.unwrap();
    assert_eq!(outcome.pages, 1);
    assert_eq!(outcome.total, 1);
    assert_eq!(renew_calls.load(Ordering::SeqCst), 1);

    let requests = transport.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0].headers["Authorization"],
        "Bearer tok_session_old_1234567890"
    );
    assert_eq!(
        requests[1].headers["Authorization"],
        "Bearer tok_session_new_1234567890"
    );
    assert_eq!(
        requests[0].url.host_str(),
        Some("gateway-front-external.nio.com")
    );
    assert!(!requests[0]
        .headers
        .keys()
        .any(|key| key.eq_ignore_ascii_case("cookie")));
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn active_session_change_refreshes_expiring_token_before_first_request() {
    let root = temp_root("session-expiring");
    let now = 1_767_225_600_000i64;
    let transport = MockTransport::new(vec![http_body(
        200,
        page(&[order("o1", 100, "done")], false, None),
    )]);
    let mut job = session_job(&root, session_login(Some(now - 60_000)), now);
    job.renew = Some(RenewHook::new(|_prior| {
        Box::pin(async {
            Some(WebLogin {
                token: "tok_session_fresh_1234567890".into(),
                expires_at: Some(1_767_230_000_000),
                user_id: "user-1".into(),
                partition: None,
            })
        })
    }));
    let outcome = run_change_job_with(&job, &transport).await.unwrap();
    assert_eq!(outcome.total, 1);
    let requests = transport.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers["Authorization"],
        "Bearer tok_session_fresh_1234567890"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn active_session_change_without_login_fails_with_auth_error() {
    let root = temp_root("session-nologin");
    let now = 1_767_225_600_000i64;
    let transport = MockTransport::new(Vec::new());
    let mut job = session_job(&root, session_login(None), now);
    job.login = None;
    let err = run_change_job_with(&job, &transport).await.unwrap_err();
    assert_eq!(err.kind, "auth");
    assert!(err.message.contains("请先登录蔚来账号"));
    assert!(transport.requests.lock().unwrap().is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn meta_error_kind_is_generic_for_html_and_missing_token_errors() {
    let root = temp_root("meta-html");
    let files = root.join("data");
    let (base, _, handle) = spawn_server(1, |_, _| {
        (200, "<html><body>oops</body></html>".to_string())
    })
    .await;
    let job = ChangeJob::new(
        files.clone(),
        files.clone(),
        env(&[
            ("NIO_CHANGE_API_MODE", "raw"),
            ("NIO_CHANGE_API_URL", &format!("{base}/orders")),
            ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
        ]),
        None,
        100,
    );
    let err = run_change_job(job).await.unwrap_err();
    handle.await.unwrap();
    assert!(err.message.contains("HTML"));
    let meta = read_json(&files.join("last-fetch-change.json"));
    assert_eq!(meta["ok"], false);
    assert_eq!(meta["errorKind"], "generic");
    let slots = read_json(&files.join("auth-slots.json"));
    assert_eq!(slots["change"]["kind"], "sign");
    std::fs::remove_dir_all(&root).unwrap();

    let root2 = temp_root("meta-notoken");
    let files2 = root2.join("data");
    let job2 = ChangeJob::new(
        files2.clone(),
        files2.clone(),
        env(&[
            ("NIO_CHANGE_API_MODE", "raw"),
            ("NIO_CHANGE_API_URL", "https://example.test/orders"),
        ]),
        None,
        200,
    );
    let err2 = run_change_job(job2).await.unwrap_err();
    assert!(err2.message.contains("未配置换电 Token"));
    assert_eq!(
        read_json(&files2.join("last-fetch-change.json"))["errorKind"],
        "generic"
    );
    assert_eq!(
        read_json(&files2.join("auth-slots.json"))["change"]["kind"],
        "auth"
    );
    std::fs::remove_dir_all(&root2).unwrap();
}

#[tokio::test]
async fn env_token_fallback_retries_with_second_token() {
    let root = temp_root("token-fallback");
    let (base, captured, handle) = spawn_server(2, |idx, _| {
        if idx == 0 {
            (
                200,
                json!({"resultCode": "0002", "resultMsg": "token invalid"}).to_string(),
            )
        } else {
            (200, page(&[order("o1", 100, "done")], false, None))
        }
    })
    .await;
    let mut job = cursor_job(&root, &base);
    job.env.insert(
        "NIO_VEHICLE_ACCESS_TOKEN".into(),
        "tok_vehicle_1234567890abcdef".into(),
    );
    let outcome = run_change_job(job).await.unwrap();
    handle.await.unwrap();
    assert_eq!(outcome.pages, 1);
    let requests = captured.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]
        .to_ascii_lowercase()
        .contains("authorization: bearer tok_change_1234567890abcdef"));
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer tok_vehicle_1234567890abcdef"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn scoped_change_run_records_orders_into_root_data_database() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("scoped-db");
        let db_dir = root.join("data");
        std::fs::create_dir_all(&db_dir).unwrap();
        drop(Store::open_file(&db_dir.join("nio-mate.db")).unwrap());
        let files_dir = root.join("profiles").join("p1").join("v1");
        std::fs::create_dir_all(&files_dir).unwrap();
        let (base, _, handle) = spawn_server(1, |_, _| {
            (200, page(&[order("o1", 100, "done")], false, None))
        })
        .await;
        let job = ChangeJob::new(
            db_dir.clone(),
            files_dir.clone(),
            env(&[
                ("NIO_CHANGE_API_MODE", "raw"),
                ("NIO_CHANGE_API_URL", &format!("{base}/orders")),
                ("NIO_CHANGE_ACCESS_TOKEN", "tok_change_1234567890abcdef"),
            ]),
            None,
            100,
        );
        let outcome = run_change_job(job).await.unwrap();
        handle.await.unwrap();
        assert_eq!(outcome.orders_recorded, 1);
        assert!(
            !root.join("nio-mate.db").exists(),
            "a stray database must not be created beside profiles/"
        );
        let store = Store::open_file(&db_dir.join("nio-mate.db")).unwrap();
        let orders = store.read_recent_orders("local", 10).unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0]["orderNo"], "o1");
        std::fs::remove_dir_all(&root).unwrap();
    });
}

#[test]
fn saving_change_config_wakes_the_change_poller() {
    let _guard = flight_test_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let f = ws_fixture("NIO_CHANGE_API_MODE=raw\n");
        triggers().change.store(false, Ordering::SeqCst);
        let res =
            f.ws.serve(WorkspaceRequest {
                method: "PUT".into(),
                path: "/api/config/change".into(),
                query: String::new(),
                headers: vec![],
                body: br#"{"NIO_CHANGE_ACCESS_TOKEN":"tok_x"}"#.to_vec(),
                scope: None,
            })
            .await;
        assert_eq!(res.status, 200);
        assert!(triggers().change.load(Ordering::SeqCst));
        triggers().change.store(false, Ordering::SeqCst);
        assert_eq!(
            std::fs::read_to_string(&f.env_file).unwrap(),
            "NIO_CHANGE_API_MODE=raw\nNIO_CHANGE_ACCESS_TOKEN=tok_x\n"
        );
        drop(f);
    });
}

fn onvo_job(root: &Path) -> ChangeJob {
    let mut login = session_login(None);
    login.brand = nio_auth::Brand::Onvo;
    session_job(root, login, 1_767_225_600_000)
}

fn onvo_orders(numbers: std::ops::Range<usize>, more: impl Into<Option<bool>>) -> HttpResponse {
    let order = |n: usize| {
        json!({"order_no": format!("L{n}"), "order_type": "pe_shaman_change",
            "create_time": 1_767_000_000 + n, "order_status_name": "已完成",
            "resource_address": "示例路 蔚来换电站", "vehicle_id": "vehicle-1"})
    };
    let orders: Vec<_> = numbers.map(order).collect();
    let list = json!({"data": orders, "has_more": more.into()});
    let body = json!({"result_code": "success", "result_data": list});
    http_body(200, body.to_string())
}

/// What NIO's own address answers for an ONVO account: nothing, and that this is all.
fn no_orders() -> HttpResponse {
    let body = json!({"resultCode": "0000", "resultData": {"data": [], "hasMore": false}});
    http_body(200, body.to_string())
}

#[tokio::test]
async fn onvo_orders_come_from_its_own_list_and_none_are_left_out() {
    let root = temp_root("onvo");
    let job = onvo_job(&root);
    // An older version found nothing at NIO's address and took that for everything.
    let state = json!({"backfillComplete": true, "backfillOffset": 0, "lastBackfillAt": 1});
    seed_ledger(&job.files_dir, state, &[]);
    let read = |answers: Vec<HttpResponse>| {
        let nio = MockTransport::new(answers);
        let job = &job;
        async move {
            let outcome = run_change_job_with(job, &nio).await;
            let asked = nio.requests.into_inner().unwrap();
            let part = |request: &HttpRequest| {
                let onvo = request.url.path() == "/moat/1100023/n/a/oip/serviceOrder/getTabOrder";
                let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
                onvo.then(|| body["offset"].as_i64().unwrap())
            };
            let asked: Vec<_> = asked.iter().map(part).collect();
            (outcome.ok().map(|outcome| outcome.total), asked)
        }
    };
    let refused = || http_body(200, json!({"result_code": "auth_failed"}).to_string());
    let strange = json!({"result_code": "success", "data": {"list": [], "has_more": true}});
    // Refused, or not what was expected: the address that was used before gets its turn.
    for answer in [refused(), http_body(200, strange.to_string())] {
        let expected = (Some(0), vec![Some(0), None]);
        assert_eq!(read(vec![answer, no_orders()]).await, expected);
    }
    // Broken off after the first page, then the same page twice: that is not everything yet.
    let first = || onvo_orders(0..10, true);
    assert_eq!(read(vec![first()]).await, (None, vec![Some(0), Some(10)]));
    let stuck = (Some(10), vec![Some(0), Some(10)]);
    assert_eq!(read(vec![first(), first()]).await, stuck);
    // No connection is no refusal, and what NIO's address says does not end the reading.
    assert_eq!(read(vec![]).await, (None, vec![Some(0)]));
    assert_eq!(read(vec![refused(), no_orders()]).await.0, Some(10));
    let whole = (Some(12), vec![Some(0), Some(10)]);
    assert_eq!(read(vec![first(), onvo_orders(10..12, false)]).await, whole);
    assert_eq!(read(vec![first()]).await, (Some(12), vec![Some(0)]));

    let store = Store::open_data_dir(&job.db_dir).unwrap();
    let archive = store.swap_archive("profile-1", "vehicle-1").unwrap();
    assert_eq!((archive.swaps.len(), archive.stations.len()), (12, 1));
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn firefly_orders_are_asked_for_the_way_its_app_does() {
    let root = temp_root("firefly");
    let mut login = session_login(None);
    login.brand = nio_auth::Brand::Firefly;
    let job = session_job(&root, login, 1_767_225_600_000);
    let order = json!({"orderNo": "F1", "orderType": "pe_shaman_change", "createTime": 1_767_000_000,
        "orderStatusName": "已完成", "resourceAddress": "示例路 蔚来换电站", "vehicleId": "vehicle-1"});
    let body = json!({"resultCode": "0000", "resultData": {"data": [order], "hasMore": false}});
    let nio = MockTransport::new(vec![http_body(200, body.to_string())]);
    let outcome = run_change_job_with(&job, &nio).await.unwrap();
    assert_eq!(outcome.total, 1);
    let asked = nio.requests.into_inner().unwrap();
    assert_eq!(asked.len(), 1);
    let path = "/firefly/moat/2001399/n/a/oip/serviceOrder/getTabOrder";
    assert_eq!(asked[0].url.path(), path);
    assert_eq!(asked[0].headers["x-request-brand"], "fy");
    let question: Value = serde_json::from_str(asked[0].body.as_deref().unwrap()).unwrap();
    let expected = json!({"appVersion": "1.0.2", "offset": 0, "limit": 10, "orderTypes": []});
    assert_eq!(question, expected);
    let store = Store::open_data_dir(&job.db_dir).unwrap();
    let archive = store.swap_archive("profile-1", "vehicle-1").unwrap();
    assert_eq!(archive.swaps.len(), 1);
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn an_onvo_order_that_names_no_car_is_left_out() {
    let root = temp_root("onvo-nameless");
    let job = onvo_job(&root);
    let nameless = || {
        let mut answer = onvo_orders(0..3, None);
        let text = String::from_utf8(answer.body).unwrap();
        answer.body = text.replace("\"vehicle_id\"", "\"other\"").into_bytes();
        answer
    };
    // A list that never names a car is of no use: the address that was used before gets its turn.
    let nio = MockTransport::new(vec![nameless(), no_orders()]);
    run_change_job_with(&job, &nio).await.unwrap();
    assert_eq!(nio.requests.into_inner().unwrap().len(), 2);
    // Neither page says whether there is more; the first one is full.
    let nio = MockTransport::new(vec![onvo_orders(3..13, None), nameless()]);
    let outcome = run_change_job_with(&job, &nio).await.unwrap();
    assert_eq!((outcome.fetched, outcome.total), (13, 10));
    std::fs::remove_dir_all(&root).unwrap();
}
