use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest};
use nio_fetch::{HttpRequest, HttpResponse, Transport};
use nio_mated::stock_watch::{
    ack_alert, build_cookie, build_stock_cookie, check_stock_watch_with, find_goods_map,
    get_poll_sec, get_targets, is_in_stock, load_state, normalize_poll_sec_str,
    normalize_poll_sec_value, parse_yiyuan_url, redact_stock_response, run_stock_watch_check,
    save_auth, save_poll_sec, stock_fingerprint, stock_watch_file, stock_watch_headers,
    StockWatchJob,
};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::collections::BTreeMap;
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
    let root = std::env::temp_dir().join(format!("nio-stock-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(root.join("data")).unwrap();
    root
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn http_body(status: u16, body: String) -> HttpResponse {
    HttpResponse {
        status,
        body: body.into_bytes(),
    }
}

fn ok_body(goods: Value) -> HttpResponse {
    http_body(200, json!({"code": 0, "goodsMap": goods}).to_string())
}

type MockHandler =
    dyn Fn(&HttpRequest, usize) -> Result<HttpResponse, String> + Send + Sync + 'static;

struct MockTransport {
    requests: Mutex<Vec<HttpRequest>>,
    count: AtomicUsize,
    handler: Box<MockHandler>,
}

impl MockTransport {
    fn new(
        handler: impl Fn(&HttpRequest, usize) -> Result<HttpResponse, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            requests: Mutex::new(Vec::new()),
            count: AtomicUsize::new(0),
            handler: Box::new(handler),
        }
    }

    fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let idx = self.count.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(request.clone());
        (self.handler)(&request, idx)
    }
}

fn job_with(
    root: &Path,
    env_pairs: &[(&str, &str)],
    sleeps: Option<Arc<Mutex<Vec<u64>>>>,
) -> StockWatchJob {
    let mut job = StockWatchJob::new(
        root.join("data"),
        root.join("notices.json"),
        root.join("config.env"),
        env(env_pairs),
    );
    if let Some(sleeps) = sleeps {
        job.sleep = Some(Arc::new(move |ms| {
            sleeps.lock().unwrap().push(ms);
            Box::pin(async {})
        }));
    }
    job
}

const SWAP_URL: &str =
    "https://example.test/yiyuan/#/detail?activityId=a1&goodsId=g1&channelId=c1&platformTp=T0098";

fn swap_env<'a>(extra: &'a [(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut out = vec![("NIO_STOCK_WATCH_URL", SWAP_URL)];
    out.extend_from_slice(extra);
    out
}

fn goods_in_stock(name: &str) -> Value {
    json!({"goodsId": "g1", "id": "g1", "name": name, "stock": 5, "stockStatus": 0, "btnName": "立即购买"})
}

fn goods_out_of_stock() -> Value {
    json!({"goodsId": "g1", "id": "g1", "name": "换电券", "stock": 0, "stockStatus": 0, "soldOutPrompt": "已售罄"})
}

// ---------------------------------------------------------------- pure helpers

#[test]
fn parse_yiyuan_url_supports_hash_and_search_queries() {
    let hash = parse_yiyuan_url(SWAP_URL).unwrap();
    assert_eq!(hash.activity_id, "a1");
    assert_eq!(hash.goods_id, "g1");
    assert_eq!(hash.channel_id, "c1");
    assert_eq!(hash.platform_tp, "T0098");

    let search = parse_yiyuan_url(
        "https://example.test/yiyuan/detail?activityId=a2&goodsId=g2&channelId=c2&platformTp=T0099",
    )
    .unwrap();
    assert_eq!(search.activity_id, "a2");
    assert_eq!(search.goods_id, "g2");
    assert_eq!(search.platform_tp, "T0099");

    assert!(parse_yiyuan_url("not a url").is_none());
    assert!(parse_yiyuan_url("https://example.test/yiyuan/#/detail?activityId=a2").is_none());
}

#[test]
fn cookie_headers_and_targets_match_node() {
    assert_eq!(
        build_stock_cookie("a=1; SZCRtoken=old; b=2", "tok_new"),
        "a=1; b=2; SZCRtoken=tok_new"
    );
    assert_eq!(build_stock_cookie("a=1", ""), "a=1");
    assert_eq!(build_stock_cookie("", ""), "");

    let configured = env(&[
        ("NIO_STOCK_WATCH_COOKIE", " a=1; SZCRtoken=old "),
        ("NIO_STOCK_WATCH_TOKEN", " tok_123 "),
    ]);
    assert_eq!(build_cookie(&configured), "a=1; SZCRtoken=tok_123");
    let headers = stock_watch_headers(&configured);
    assert_eq!(
        headers.get("Content-Type").map(String::as_str),
        Some("application/json")
    );
    assert!(headers.get("User-Agent").unwrap().contains("Chrome/131"));
    assert_eq!(
        headers.get("Referer").map(String::as_str),
        Some("https://vtravel.link2shops.com/yiyuan/")
    );
    assert_eq!(
        headers.get("Origin").map(String::as_str),
        Some("https://vtravel.link2shops.com")
    );
    assert_eq!(
        headers.get("Cookie").map(String::as_str),
        Some("a=1; SZCRtoken=tok_123")
    );
    assert_eq!(headers.get("token").map(String::as_str), Some("tok_123"));

    let anonymous = stock_watch_headers(&env(&[]));
    assert!(!anonymous.contains_key("Cookie"));
    assert!(!anonymous.contains_key("token"));

    let targets = get_targets(&env(&[("NIO_STOCK_WATCH_URL", SWAP_URL)]));
    assert_eq!(targets.len(), 2);
    assert_eq!(targets[0].id, "swap");
    assert_eq!(targets[0].url, SWAP_URL);
    assert_eq!(targets[1].id, "drive");
    assert!(targets[1]
        .url
        .contains("activityId=5b72b19680554b599eba64602e60fe51"));
    let defaults = get_targets(&env(&[]));
    assert!(defaults[0]
        .url
        .contains("activityId=7979aea378db4b81ad4e9ab7e7511e67"));
}

#[test]
fn poll_sec_normalizes_defaults_minimum_and_invalid_values() {
    assert_eq!(get_poll_sec(&env(&[])), 300);
    assert_eq!(get_poll_sec(&env(&[("NIO_STOCK_WATCH_POLL_SEC", "")])), 300);
    assert_eq!(
        get_poll_sec(&env(&[("NIO_STOCK_WATCH_POLL_SEC", "not-a-number")])),
        300
    );
    assert_eq!(get_poll_sec(&env(&[("NIO_STOCK_WATCH_POLL_SEC", "5")])), 60);
    assert_eq!(
        get_poll_sec(&env(&[("NIO_STOCK_WATCH_POLL_SEC", "600")])),
        600
    );
    assert_eq!(
        get_poll_sec(&env(&[("NIO_STOCK_WATCH_POLL_SEC", "120.9")])),
        120
    );
    assert_eq!(normalize_poll_sec_str(""), 300);
    assert_eq!(normalize_poll_sec_value(None), 300);
    assert_eq!(normalize_poll_sec_value(Some(&json!(null))), 60);
    assert_eq!(normalize_poll_sec_value(Some(&json!("50"))), 60);
    assert_eq!(normalize_poll_sec_value(Some(&json!("120abc"))), 300);
    assert_eq!(normalize_poll_sec_value(Some(&json!(300.9))), 300);
    assert_eq!(normalize_poll_sec_value(Some(&json!(true))), 60);
    assert_eq!(normalize_poll_sec_value(Some(&json!(900))), 900);
}

#[test]
fn save_auth_and_poll_sec_write_config_env_and_reload_state() {
    let root = temp_root("save-config");
    std::fs::write(
        root.join("config.env"),
        "# comment\nOTHER=1\nNIO_STOCK_WATCH_COOKIE=old\n",
    )
    .unwrap();
    let job = job_with(&root, &[], None);

    save_auth(
        &job,
        Some("  a=1; SZCRtoken=old  "),
        Some("  tok_fake_123  "),
    )
    .unwrap();
    let content = std::fs::read_to_string(root.join("config.env")).unwrap();
    assert!(content.contains("NIO_STOCK_WATCH_COOKIE=\"a=1; SZCRtoken=old\""));
    assert!(content.contains("NIO_STOCK_WATCH_TOKEN=tok_fake_123"));
    assert!(content.contains("OTHER=1"));
    assert!(content.contains("# comment"));

    let state = load_state(&job);
    assert!(state.cookie_configured);
    assert!(state.token_configured);
    let state_json = serde_json::to_string(&state).unwrap();
    assert!(!state_json.contains("tok_fake_123"));
    assert!(!state_json.contains("SZCRtoken"));

    // Only keys present in the body are updated.
    save_auth(&job, None, Some("tok_second")).unwrap();
    let content = std::fs::read_to_string(root.join("config.env")).unwrap();
    assert!(content.contains("NIO_STOCK_WATCH_COOKIE=\"a=1; SZCRtoken=old\""));
    assert!(content.contains("NIO_STOCK_WATCH_TOKEN=tok_second"));
    // Empty updates leave the file untouched.
    let before = content.clone();
    save_auth(&job, None, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("config.env")).unwrap(),
        before
    );

    let normalized = save_poll_sec(&job, Some(&json!(10))).unwrap();
    assert_eq!(normalized, 60);
    let content = std::fs::read_to_string(root.join("config.env")).unwrap();
    assert!(content.contains("NIO_STOCK_WATCH_POLL_SEC=60"));
    assert_eq!(load_state(&job).poll_sec, 60);

    let normalized = save_poll_sec(&job, Some(&json!("oops"))).unwrap();
    assert_eq!(normalized, 300);
    assert!(std::fs::read_to_string(root.join("config.env"))
        .unwrap()
        .contains("NIO_STOCK_WATCH_POLL_SEC=300"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn goods_map_stock_fingerprint_and_redaction_match_node() {
    let direct = json!({"goodsMap": {"goodsId": "g1", "stock": 2, "stockStatus": "1"}});
    let map = find_goods_map(direct.as_object().unwrap(), "g1").unwrap();
    assert!(is_in_stock(map));
    assert!(is_in_stock(json!({"stock": "3"}).as_object().unwrap()));
    assert!(is_in_stock(
        json!({"stockStatus": "1"}).as_object().unwrap()
    ));
    assert!(!is_in_stock(
        json!({"stock": 0, "stockStatus": 0}).as_object().unwrap()
    ));

    let nested = json!({
        "data": {"list": [
            {"id": "other", "stock": 9, "stockStatus": 1},
            {"goodsId": "g2", "stock": 0, "stockStatus": 0}
        ]}
    });
    assert_eq!(
        find_goods_map(nested.as_object().unwrap(), "g2")
            .unwrap()
            .get("goodsId")
            .unwrap(),
        "g2"
    );
    let fallback = json!({"data": {"item": {"stock": 4, "stockStatus": 1}}});
    let found = find_goods_map(fallback.as_object().unwrap(), "missing").unwrap();
    assert_eq!(found.get("stock").unwrap(), 4);

    let goods = json!({
        "id": "g1",
        "name": "换电券",
        "stock": 5,
        "stockStatus": 0,
        "btnName": "购买",
        "jumpBtnName": null,
        "unknown": "ignored"
    });
    assert_eq!(
        stock_fingerprint(goods.as_object()).unwrap(),
        r#"{"id":"g1","name":"换电券","stock":5,"stockStatus":0,"btnName":"购买","jumpBtnName":null,"soldOutPrompt":null}"#
    );
    assert_eq!(stock_fingerprint(None), None);

    let raw = json!({
        "code": 0,
        "mobile": "13800000000",
        "data": {
            "token": "secret",
            "Authorization": "Bearer x",
            "cookie": "a=1",
            "userPhone": "x",
            "clientSecret": "y",
            "goodsIntroduction": "介绍文字",
            "appGoodsIntroduction": 12345,
            "list": [{"accessToken": "z", "ok": true}]
        }
    });
    let redacted = redact_stock_response(&raw);
    assert_eq!(redacted["mobile"], "[redacted]");
    assert_eq!(redacted["data"]["token"], "[redacted]");
    assert_eq!(redacted["data"]["Authorization"], "[redacted]");
    assert_eq!(redacted["data"]["cookie"], "[redacted]");
    assert_eq!(redacted["data"]["userPhone"], "[redacted]");
    assert_eq!(redacted["data"]["clientSecret"], "[redacted]");
    assert_eq!(redacted["data"]["goodsIntroduction"], "[已省略 4 字符]");
    assert_eq!(redacted["data"]["appGoodsIntroduction"], "[已省略 5 字符]");
    assert_eq!(redacted["data"]["list"][0]["accessToken"], "[redacted]");
    assert_eq!(redacted["data"]["list"][0]["ok"], true);
    assert_eq!(redacted["code"], 0);
}

// ---------------------------------------------------------------- checks

#[test]
fn check_reports_in_stock_out_of_stock_unknown_and_errors() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("statuses");
        let job = job_with(&root, &swap_env(&[]), None);

        // Out of stock on first run must not alert.
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_out_of_stock())));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        let swap = &state.items[0];
        assert_eq!(swap.id, "swap");
        assert_eq!(swap.name, "换电券");
        assert!(swap.ok);
        assert_eq!(swap.status, "out_of_stock");
        assert_eq!(swap.label, "商品库存不足");
        assert_eq!(swap.detected_text.as_deref(), Some("商品库存不足"));
        assert_eq!(swap.goods_name.as_deref(), Some("换电券"));
        assert!(!swap.alert);
        assert!(swap.evidence.as_deref().unwrap().contains(
            "stock=0；stockStatus=0；有货条件：stock>0 不满足，stockStatus=1 不满足；首次记录响应"
        ));
        // Partial run keeps target order and the drive placeholder.
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[1].id, "drive");
        assert_eq!(state.items[1].status, "unknown");
        assert_eq!(state.items[1].label, "尚未检查");

        // In stock transition alerts and the desktop queue receives the item.
        let queue = root.join("desktop.json");
        let alert_job = job_with(
            &root,
            &swap_env(&[("NIO_DESKTOP_NOTIFY_FILE", queue.to_str().unwrap())]),
            None,
        );
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券 10 次"))));
        let state = check_stock_watch_with(&transport, &alert_job, Some("swap"), false)
            .await
            .unwrap();
        let swap = &state.items[0];
        assert_eq!(swap.status, "in_stock");
        assert_eq!(swap.label, "有货");
        assert_eq!(swap.detected_text.as_deref(), Some("stock=5"));
        assert!(swap
            .evidence
            .as_deref()
            .unwrap()
            .contains("有货条件：stock>0 满足，stockStatus=1 不满足"));
        assert_eq!(swap.goods_name.as_deref(), Some("换电券 10 次"));
        assert!(!swap.alert, "delivered alerts are cleared");
        let queued = read_json(&queue);
        let queued = queued.as_array().unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0]["title"], "换电券 有货");
        assert_eq!(queued[0]["body"], "换电券 10 次 现在有货了");
        assert_eq!(queued[0]["tag"], "stock");
        assert_eq!(
            read_json(&stock_watch_file(&root.join("data")))["items"][0]["alert"],
            false
        );

        // Same in-stock response again: no transition, no response change, no alert.
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券 10 次"))));
        let state = check_stock_watch_with(&transport, &alert_job, Some("swap"), false)
            .await
            .unwrap();
        assert!(!state.items[0].alert);
        assert!(state.items[0]
            .evidence
            .as_deref()
            .unwrap()
            .contains("响应无变化"));
        assert_eq!(read_json(&queue).as_array().unwrap().len(), 1);

        // Somebody bought one: still in stock, so nothing new to tell.
        let mut changed = goods_in_stock("换电券 10 次");
        changed["stock"] = json!(4);
        let transport = MockTransport::new(move |_, _| Ok(ok_body(changed.clone())));
        let state = check_stock_watch_with(&transport, &alert_job, Some("swap"), false)
            .await
            .unwrap();
        assert!(!state.items[0].alert);
        assert!(state.items[0]
            .evidence
            .as_deref()
            .unwrap()
            .contains("响应有变化"));
        assert_eq!(read_json(&queue).as_array().unwrap().len(), 1);

        // Neither after a check that failed in between. Sold out and there again is new.
        let check = async |answer: Result<HttpResponse, String>| {
            let transport = MockTransport::new(move |_, _| answer.clone());
            check_stock_watch_with(&transport, &alert_job, Some("swap"), false)
                .await
                .unwrap();
            read_json(&queue).as_array().unwrap().len()
        };
        let here = || Ok(ok_body(goods_in_stock("换电券 10 次")));
        assert_eq!(check(Err("network down".into())).await, 1);
        assert_eq!(check(here()).await, 1);
        assert_eq!(check(Ok(ok_body(goods_out_of_stock()))).await, 1);
        assert_eq!(check(Err("network down".into())).await, 1);
        assert_eq!(check(here()).await, 2);

        // An answer without the product does not tell, and the same product is not new after it.
        let untold = || Ok(http_body(200, r#"{"code":0}"#.to_string()));
        assert_eq!(check(untold()).await, 2);
        assert_eq!(check(untold()).await, 2);
        assert_eq!(check(here()).await, 2);
        // Another product is.
        let mut other = alert_job.clone();
        other.env.insert(
            "NIO_STOCK_WATCH_URL".into(),
            SWAP_URL.replace("goodsId=g1", "goodsId=g2"),
        );
        let transport = MockTransport::new(|_, _| {
            let mut goods = goods_in_stock("换电券 5 次");
            goods["goodsId"] = json!("g2");
            Ok(ok_body(goods))
        });
        check_stock_watch_with(&transport, &other, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(read_json(&queue).as_array().unwrap().len(), 3);

        // No goodsMap + no auth -> unknown (未登录); with token -> unknown.
        let transport = MockTransport::new(|_, _| Ok(http_body(200, r#"{"code":0}"#.to_string())));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].status, "unknown");
        assert_eq!(state.items[0].label, "无法确认（未登录）");
        assert_eq!(state.items[0].detected_text, None);
        assert!(state.items[0]
            .evidence
            .as_deref()
            .unwrap()
            .starts_with("stock=无 goodsMap；stockStatus=无 goodsMap"));

        let authed = job_with(
            &root,
            &swap_env(&[("NIO_STOCK_WATCH_TOKEN", "tok_fake")]),
            None,
        );
        let transport = MockTransport::new(|_, _| Ok(http_body(200, r#"{"code":0}"#.to_string())));
        let state = check_stock_watch_with(&transport, &authed, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].status, "unknown");
        assert_eq!(state.items[0].label, "无法确认");

        // Error shapes.
        let invalid = job_with(&root, &[("NIO_STOCK_WATCH_URL", "not a url")], None);
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("x"))));
        let state = check_stock_watch_with(&transport, &invalid, Some("swap"), false)
            .await
            .unwrap();
        assert!(!state.items[0].ok);
        assert_eq!(state.items[0].status, "error");
        assert_eq!(state.items[0].label, "链接无效");
        assert_eq!(
            state.items[0].error.as_deref(),
            Some("无法解析商品链接参数")
        );
        assert_eq!(
            state.items[0].evidence.as_deref(),
            Some("无法解析商品链接参数")
        );
        assert_eq!(state.items[0].detected_text, None);

        let transport = MockTransport::new(|_, _| {
            Ok(http_body(
                200,
                r#"{"code":1,"msg":"登录已失效"}"#.to_string(),
            ))
        });
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].label, "检查失败");
        assert_eq!(state.items[0].error.as_deref(), Some("登录已失效"));
        assert_eq!(state.items[0].evidence.as_deref(), Some("登录已失效"));

        let transport = MockTransport::new(|_, _| Ok(http_body(200, r#"{"code":2}"#.to_string())));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].error.as_deref(), Some("接口错误 (2)"));

        let transport = MockTransport::new(|_, _| Ok(http_body(200, "[]".to_string())));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].error.as_deref(), Some("接口返回格式异常"));

        let transport = MockTransport::new(|_, _| Ok(http_body(200, "not-json".to_string())));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].label, "检查失败");
        assert!(state.items[0].error.is_some());

        let transport = MockTransport::new(|_, _| Err("network down".to_string()));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].error.as_deref(), Some("network down"));

        // Request body carries the parsed params and headers.
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_out_of_stock())));
        check_stock_watch_with(&transport, &authed, Some("swap"), false)
            .await
            .unwrap();
        let request = transport.requests().pop().unwrap();
        assert_eq!(request.method, "POST");
        let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
        assert_eq!(
            body,
            json!({"activityId":"a1","goodsId":"g1","channelId":"c1","platformTp":"T0098"})
        );
        assert_eq!(
            request.headers.get("token").map(String::as_str),
            Some("tok_fake")
        );
        assert_eq!(
            request.headers.get("Cookie").map(String::as_str),
            Some("SZCRtoken=tok_fake")
        );
        assert_eq!(
            request.headers.get("Origin").map(String::as_str),
            Some("https://vtravel.link2shops.com")
        );

        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn check_retries_once_when_api_reports_frequent_requests() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("frequent");
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        let job = job_with(&root, &swap_env(&[]), Some(sleeps.clone()));
        let transport = MockTransport::new(|_, idx| {
            if idx == 0 {
                Ok(http_body(
                    200,
                    r#"{"code":1,"msg":"访问过于频繁，请稍后再试"}"#.to_string(),
                ))
            } else {
                Ok(ok_body(goods_in_stock("换电券")))
            }
        });
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].status, "in_stock");
        assert_eq!(state.items[0].label, "有货");
        assert_eq!(transport.requests().len(), 2);
        assert_eq!(*sleeps.lock().unwrap(), vec![3000]);
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn full_check_checks_targets_in_order_with_inter_target_delay() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("targets");
        let sleeps = Arc::new(Mutex::new(Vec::new()));
        let job = job_with(&root, &[], Some(sleeps.clone()));
        let transport = MockTransport::new(|request, _| {
            let body: Value = serde_json::from_str(request.body.as_deref().unwrap()).unwrap();
            let goods_id = body["goodsId"].as_str().unwrap().to_string();
            Ok(ok_body(json!({
                "goodsId": goods_id,
                "id": goods_id,
                "name": "商品",
                "stock": 3,
                "stockStatus": 0
            })))
        });
        let state = check_stock_watch_with(&transport, &job, None, false)
            .await
            .unwrap();
        assert_eq!(*sleeps.lock().unwrap(), vec![2000]);
        assert_eq!(state.items.len(), 2);
        assert_eq!(state.items[0].id, "swap");
        assert_eq!(state.items[0].status, "in_stock");
        assert_eq!(state.items[1].id, "drive");
        assert_eq!(state.items[1].status, "in_stock");
        let requests = transport.requests();
        assert_eq!(requests.len(), 2);
        let first: Value = serde_json::from_str(requests[0].body.as_deref().unwrap()).unwrap();
        let second: Value = serde_json::from_str(requests[1].body.as_deref().unwrap()).unwrap();
        assert_eq!(first["activityId"], "7979aea378db4b81ad4e9ab7e7511e67");
        assert_eq!(second["activityId"], "5b72b19680554b599eba64602e60fe51");
        assert_eq!(second["platformTp"], "T0099");
        std::fs::remove_dir_all(root).unwrap();
    });
}

#[test]
fn partial_check_merges_saved_other_targets_and_placeholder() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("partial");
        let data = root.join("data");
        let saved_drive = json!({
            "id": "drive",
            "name": "驾享订单",
            "ok": true,
            "status": "in_stock",
            "label": "有货",
            "detectedText": "stock=1",
            "evidence": "saved",
            "responseFingerprint": "fp",
            "goodsName": "驾享券",
            "at": 111,
            "error": null,
            "url": "https://saved",
            "alert": false
        });
        std::fs::write(
            stock_watch_file(&data),
            json!({"items": [saved_drive, {"id": "unknown", "status": "in_stock"}]}).to_string(),
        )
        .unwrap();
        let job = job_with(&root, &swap_env(&[]), None);
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券"))));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].id, "swap");
        assert_eq!(state.items[1].id, "drive");
        // 旧版本存下的名字换成现在的
        assert_eq!(state.items[1].name, "驾享券");
        assert_eq!(state.items[1].goods_name.as_deref(), Some("驾享券"));
        assert_eq!(state.items[1].at, 111);
        assert_eq!(state.items[1].label, "有货");

        // Without a saved drive item the placeholder keeps target order.
        let root2 = temp_root("partial2");
        let job2 = job_with(&root2, &swap_env(&[]), None);
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券"))));
        let state = check_stock_watch_with(&transport, &job2, Some("swap"), false)
            .await
            .unwrap();
        assert_eq!(state.items[0].id, "swap");
        assert_eq!(state.items[1].id, "drive");
        assert_eq!(state.items[1].label, "尚未检查");
        assert_eq!(state.items[1].at, 0);
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(root2).unwrap();
    });
}

#[test]
fn alert_title_body_variants_and_enqueue_failure_keeps_flags() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let root = temp_root("alerts");
        let queue = root.join("desktop.json");
        let job = job_with(
            &root,
            &swap_env(&[("NIO_DESKTOP_NOTIFY_FILE", queue.to_str().unwrap())]),
            None,
        );
        // In stock without goodsName uses the fallback body.
        let mut goods = goods_in_stock("");
        goods["goodsName"] = json!("");
        goods["name"] = json!("");
        goods["id"] = json!("g1");
        goods["goodsId"] = json!("g1");
        let transport = MockTransport::new(move |_, _| Ok(ok_body(goods.clone())));
        check_stock_watch_with(&transport, &job, Some("swap"), false)
            .await
            .unwrap();
        let queued = read_json(&queue);
        assert_eq!(queued[0]["title"], "换电券 有货");
        assert_eq!(queued[0]["body"], "监控的商品现在有货了");

        // Sold out before it was told: nothing is told any more.
        let root2 = temp_root("alerts-out");
        let queue2 = root2.join("desktop.json");
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_out_of_stock())));
        let job2 = job_with(
            &root2,
            &swap_env(&[("NIO_DESKTOP_NOTIFY_FILE", queue2.to_str().unwrap())]),
            None,
        );
        let first = check_stock_watch_with(&transport, &job2, Some("swap"), false)
            .await
            .unwrap();
        assert!(!first.items[0].alert);
        // Simulate an undelivered alert on a non-in_stock item with the same response.
        let mut file = read_json(&stock_watch_file(&root2.join("data")));
        file["items"][0]["alert"] = json!(true);
        std::fs::write(stock_watch_file(&root2.join("data")), file.to_string()).unwrap();
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_out_of_stock())));
        let state = check_stock_watch_with(&transport, &job2, Some("swap"), false)
            .await
            .unwrap();
        assert!(!state.items[0].alert);
        assert!(!queue2.exists());

        // Without a desktop shell it waits for the apps that connect.
        let docker = job_with(&root2, &swap_env(&[]), None);
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券"))));
        check_stock_watch_with(&transport, &docker, Some("swap"), false)
            .await
            .unwrap();
        let waiting = read_json(&root2.join("notices.json"));
        assert_eq!(waiting[0]["title"], "换电券 有货");

        // Enqueue failure keeps the alert flag pending.
        let root3 = temp_root("alerts-fail");
        let blocked = root3.join("blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        let job3 = job_with(
            &root3,
            &swap_env(&[("NIO_DESKTOP_NOTIFY_FILE", blocked.to_str().unwrap())]),
            None,
        );
        let transport = MockTransport::new(|_, _| Ok(ok_body(goods_in_stock("换电券"))));
        let state = check_stock_watch_with(&transport, &job3, Some("swap"), false)
            .await
            .unwrap();
        assert!(state.items[0].alert);
        assert_eq!(
            read_json(&stock_watch_file(&root3.join("data")))["items"][0]["alert"],
            true
        );
        std::fs::remove_dir_all(root).unwrap();
        std::fs::remove_dir_all(root2).unwrap();
        std::fs::remove_dir_all(root3).unwrap();
    });
}

#[test]
fn load_state_merges_saved_items_legacy_format_and_ack() {
    let root = temp_root("load-ack");
    let job = job_with(
        &root,
        &[
            ("NIO_STOCK_WATCH_URL", SWAP_URL),
            ("NIO_STOCK_WATCH_POLL_SEC", "180"),
        ],
        None,
    );
    let fresh = load_state(&job);
    assert_eq!(fresh.items.len(), 2);
    assert_eq!(fresh.items[0].id, "swap");
    assert_eq!(fresh.items[0].label, "尚未检查");
    assert_eq!(fresh.poll_sec, 180);
    assert!(!fresh.cookie_configured);
    assert!(!fresh.token_configured);

    let file = stock_watch_file(&root.join("data"));
    std::fs::write(
        &file,
        json!({"items": [
            {"id": "swap", "status": "in_stock", "label": "有货", "alert": true, "at": 5, "ok": true},
            {"id": "drive", "status": "error", "label": "检查失败", "alert": true, "at": 6, "ok": false, "error": "boom"}
        ]}).to_string(),
    )
    .unwrap();
    let loaded = load_state(&job);
    assert_eq!(loaded.items[0].status, "in_stock");
    assert!(loaded.items[0].alert);
    assert_eq!(loaded.items[1].error.as_deref(), Some("boom"));
    assert_eq!(
        loaded.items[1].url,
        get_targets(&env(&[("NIO_STOCK_WATCH_URL", SWAP_URL)]))[1].url
    );

    let acked = ack_alert(&job, Some("swap"));
    assert!(!acked.items[0].alert);
    assert!(acked.items[1].alert);
    let acked = ack_alert(&job, Some("missing"));
    assert!(!acked.items[0].alert);
    assert!(acked.items[1].alert);
    let acked = ack_alert(&job, None);
    assert!(!acked.items[0].alert);
    assert!(!acked.items[1].alert);
    let written = read_json(&file);
    assert_eq!(written["items"][1]["alert"], false);
    assert_eq!(written["pollSec"], 180);

    // Legacy single-product snapshot migrates onto the swap target.
    std::fs::write(
        &file,
        json!({"ok": true, "status": "in_stock", "label": "有货", "goodsName": "旧商品", "at": 9, "url": "https://old", "alert": true, "pollSec": 300, "cookieConfigured": false}).to_string(),
    )
    .unwrap();
    let legacy = load_state(&job);
    assert_eq!(legacy.items[0].id, "swap");
    assert_eq!(legacy.items[0].goods_name.as_deref(), Some("旧商品"));
    assert_eq!(legacy.items[0].url, "https://old");
    assert!(legacy.items[0].alert);
    assert_eq!(legacy.items[1].id, "drive");
    assert_eq!(legacy.items[1].label, "尚未检查");
    std::fs::remove_dir_all(root).unwrap();
}

// ---------------------------------------------------------------- HTTP routes

struct WsFixture {
    root: PathBuf,
    base: PathBuf,
    ws: DaemonWorkspace,
}

fn ws_fixture(env_content: &str) -> WsFixture {
    let root = temp_root("ws");
    let base = root.join("data");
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

fn req(method: &str, path: &str, query: &str, body: Vec<u8>) -> WorkspaceRequest {
    WorkspaceRequest {
        method: method.into(),
        path: path.into(),
        query: query.into(),
        headers: vec![],
        body,
        scope: None,
    }
}

fn reset_stock_triggers() {
    let flags = nio_mated::workspace::triggers();
    flags.stock_watch.store(false, Ordering::SeqCst);
    flags.stock_watch_running.store(false, Ordering::SeqCst);
    flags.stock_watch_request_seq.store(0, Ordering::SeqCst);
    flags.stock_watch_done_seq.store(0, Ordering::SeqCst);
    flags.stock_watch_pending.lock().unwrap().clear();
    flags.stock_watch_error.lock().unwrap().take();
    flags.stock_watch_next_at.store(0, Ordering::SeqCst);
    flags.stock_watch_interval_sec.store(0, Ordering::SeqCst);
    flags.stock_watch_schedule_detail.lock().unwrap().take();
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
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

type ServerHandler = dyn Fn(usize, &str) -> (u16, String) + Send + Sync + 'static;

async fn spawn_server(
    expected: usize,
    handler: impl Fn(usize, &str) -> (u16, String) + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_clone = captured.clone();
    let handler: Arc<ServerHandler> = Arc::new(handler);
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

#[test]
fn stock_watch_routes_serve_state_check_ack_and_data_file() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        reset_stock_triggers();
        let (api_url, api_reqs, api_handle) = spawn_server(1, |_, _| {
            (
                200,
                json!({"code": 0, "goodsMap": {"goodsId": "g1", "id": "g1", "name": "换电券", "stock": 2, "stockStatus": 0}})
                    .to_string(),
            )
        })
        .await;
        let env_content = format!(
            "NIO_STOCK_WATCH_URL={SWAP_URL}\nNIO_STOCK_WATCH_API_URL={api_url}/goodsDetail\nNIO_STOCK_WATCH_TOKEN=tok_fake_123\nNIO_STOCK_WATCH_COOKIE=\nNIO_STOCK_WATCH_POLL_SEC=\n"
        );
        let f = ws_fixture(&env_content);

        let res = f.ws.serve(req("GET", "/api/stock-watch", "", vec![])).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert!(body.get("ok").is_none());
        assert_eq!(body["pollSec"], 300);
        assert_eq!(body["cookieConfigured"], false);
        assert_eq!(body["tokenConfigured"], true);
        assert_eq!(body["items"][0]["label"], "尚未检查");
        assert_eq!(body["items"][1]["id"], "drive");
        assert!(!serde_json::to_string(&body).unwrap().contains("tok_fake_123"));

        // POST check?id=swap runs and logs to fetch-log.
        let res = f
            .ws
            .serve(req("POST", "/api/stock-watch/check", "id=swap", vec![]))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["items"][0]["status"], "in_stock");
        assert_eq!(body["items"][0]["label"], "有货");
        assert_eq!(body["items"][1]["id"], "drive");
        api_handle.await.unwrap();
        assert_eq!(api_reqs.lock().unwrap().len(), 1);
        let notices = read_json(&f.base.join("notices.json"));
        assert_eq!(notices[0]["title"], "换电券 有货");
        let logs = read_json(&f.base.join("fetch-log.json"));
        let logs = logs.as_array().unwrap();
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0]["slot"], "stock_watch");
        assert_eq!(logs[0]["message"], "库存 · 开始检查…");
        assert_eq!(
            logs[1]["message"],
            "库存 · 换电券 有货 · 驾享券 尚未检查"
        );
        assert_eq!(logs[1]["detail"]["kind"], "stock_watch");

        // Concurrent check -> 409.
        let flags = nio_mated::workspace::triggers();
        flags.stock_watch_running.store(true, Ordering::SeqCst);
        let res = f
            .ws
            .serve(req("POST", "/api/stock-watch/check", "id=swap", vec![]))
            .await;
        assert_eq!(res.status, 409);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body, json!({"ok": false, "error": "库存检查进行中"}));
        flags.stock_watch_running.store(false, Ordering::SeqCst);

        // /data/stock-watch.json serves the raw state file with the Node 404 shape when missing.
        let res = f
            .ws
            .serve(req("GET", "/data/stock-watch.json", "", vec![]))
            .await;
        assert_eq!(res.status, 200);
        assert_eq!(res.content_type, "application/json; charset=utf-8");
        let raw: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(raw["items"][0]["status"], "in_stock");
        std::fs::remove_file(stock_watch_file(&f.base)).unwrap();
        let res = f
            .ws
            .serve(req("GET", "/data/stock-watch.json", "", vec![]))
            .await;
        assert_eq!(res.status, 404);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body, json!({"ok": false, "error": "not_found"}));

        // ack-alert with id, then invalid body acks all.
        std::fs::write(
            stock_watch_file(&f.base),
            json!({"items": [
                {"id": "swap", "status": "in_stock", "label": "有货", "alert": true, "at": 1},
                {"id": "drive", "status": "out_of_stock", "label": "商品库存不足", "alert": true, "at": 2}
            ]}).to_string(),
        )
        .unwrap();
        let res = f
            .ws
            .serve(req(
                "POST",
                "/api/stock-watch/ack-alert",
                "",
                json!({"id": "swap"}).to_string().into_bytes(),
            ))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["items"][0]["alert"], false);
        assert_eq!(body["items"][1]["alert"], true);
        let res = f
            .ws
            .serve(req("POST", "/api/stock-watch/ack-alert", "", b"{bad".to_vec()))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["items"][0]["alert"], false);
        assert_eq!(body["items"][1]["alert"], false);

        reset_stock_triggers();
        drop(_guard);
    });
}

#[test]
fn stock_watch_auth_and_poll_sec_routes_validate_body_and_reschedule() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        reset_stock_triggers();
        let f = ws_fixture(
            "NIO_STOCK_WATCH_COOKIE=\nNIO_STOCK_WATCH_TOKEN=\nNIO_STOCK_WATCH_POLL_SEC=\n",
        );
        let flags = nio_mated::workspace::triggers();

        // 413 too large for both PUT routes.
        let huge = vec![b' '; 512 * 1024 + 1];
        let res =
            f.ws.serve(req("PUT", "/api/stock-watch/auth", "", huge.clone()))
                .await;
        assert_eq!(res.status, 413);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body, json!({"ok": false, "error": "请求体过大"}));
        let res =
            f.ws.serve(req("PUT", "/api/stock-watch/poll-sec", "", huge))
                .await;
        assert_eq!(res.status, 413);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body, json!({"ok": false, "error": "请求体过大"}));

        // Invalid JSON -> 400 {ok:false,error}.
        let res =
            f.ws.serve(req("PUT", "/api/stock-watch/auth", "", b"{bad".to_vec()))
                .await;
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);
        assert!(body["error"].is_string());
        let res =
            f.ws.serve(req(
                "PUT",
                "/api/stock-watch/poll-sec",
                "",
                b"{bad".to_vec(),
            ))
            .await;
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);

        // JSON null body -> Node throws reading cookie/pollSec -> 400 {ok:false,error}.
        let res =
            f.ws.serve(req("PUT", "/api/stock-watch/auth", "", b"null".to_vec()))
                .await;
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);
        assert!(body["error"].as_str().unwrap().contains("cookie"));
        let res =
            f.ws.serve(req(
                "PUT",
                "/api/stock-watch/poll-sec",
                "",
                b"null".to_vec(),
            ))
            .await;
        assert_eq!(res.status, 400);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], false);
        assert!(body["error"].as_str().unwrap().contains("pollSec"));

        // PUT auth saves trimmed values and returns {ok,state}.
        let res =
            f.ws.serve(req(
                "PUT",
                "/api/stock-watch/auth",
                "",
                json!({"cookie": " a=1; SZCRtoken=old ", "token": " tok_fake_123 "})
                    .to_string()
                    .into_bytes(),
            ))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["state"]["cookieConfigured"], true);
        assert_eq!(body["state"]["tokenConfigured"], true);
        assert!(!body.to_string().contains("tok_fake_123"));
        let saved = std::fs::read_to_string(f.root.join("config.env")).unwrap();
        assert!(saved.contains("NIO_STOCK_WATCH_COOKIE=\"a=1; SZCRtoken=old\""));
        assert!(saved.contains("NIO_STOCK_WATCH_TOKEN=tok_fake_123"));

        // PUT poll-sec normalizes (min 60, invalid -> 300) and reschedules when scheduler active.
        flags.scheduler_active.store(true, Ordering::SeqCst);
        let before = nio_mated::workspace::triggers()
            .stock_watch_next_at
            .load(Ordering::SeqCst);
        let res =
            f.ws.serve(req(
                "PUT",
                "/api/stock-watch/poll-sec",
                "",
                json!({"pollSec": 10}).to_string().into_bytes(),
            ))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["ok"], true);
        assert_eq!(body["pollSec"], 60);
        assert_eq!(body["state"]["pollSec"], 60);
        assert!(std::fs::read_to_string(f.root.join("config.env"))
            .unwrap()
            .contains("NIO_STOCK_WATCH_POLL_SEC=60"));
        let next_at = flags.stock_watch_next_at.load(Ordering::SeqCst);
        assert!(next_at > before);
        assert_eq!(flags.stock_watch_interval_sec.load(Ordering::SeqCst), 60);
        assert_eq!(
            flags.stock_watch_schedule_detail.lock().unwrap().as_deref(),
            Some("换电券 + 驾享券")
        );

        let res =
            f.ws.serve(req(
                "PUT",
                "/api/stock-watch/poll-sec",
                "",
                json!({"pollSec": "oops"}).to_string().into_bytes(),
            ))
            .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["pollSec"], 300);
        assert_eq!(flags.stock_watch_interval_sec.load(Ordering::SeqCst), 300);

        // Missing body fields default to 300.
        let res =
            f.ws.serve(req("PUT", "/api/stock-watch/poll-sec", "", b"{}".to_vec()))
                .await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["pollSec"], 300);

        flags.scheduler_active.store(false, Ordering::SeqCst);
        reset_stock_triggers();
        drop(_guard);
    });
}

#[test]
fn check_route_returns_500_when_triggered_run_fails() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        reset_stock_triggers();
        let f = ws_fixture(&format!(
            "NIO_STOCK_WATCH_URL={SWAP_URL}\nNIO_STOCK_WATCH_POLL_SEC=120\n"
        ));
        let flags = nio_mated::workspace::triggers();
        flags.scheduler_active.store(true, Ordering::SeqCst);
        let request = req("POST", "/api/stock-watch/check", "id=swap", vec![]);
        let ws = f.ws;
        let handle = tokio::spawn(async move { ws.serve(request).await });
        for _ in 0..300 {
            if !flags.stock_watch_pending.lock().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let seq = flags
            .stock_watch_pending
            .lock()
            .unwrap()
            .front()
            .unwrap()
            .seq;
        assert_eq!(seq, 1);
        *flags.stock_watch_error.lock().unwrap() = Some("写入失败".to_string());
        flags.stock_watch_done_seq.fetch_max(seq, Ordering::SeqCst);
        let res = tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(res.status, 500);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body, json!({"ok": false, "error": "写入失败"}));
        flags.scheduler_active.store(false, Ordering::SeqCst);
        reset_stock_triggers();
        drop(_guard);
    });
}

#[test]
fn fetch_log_overlay_reports_stock_watch_running_and_schedule() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        reset_stock_triggers();
        let f = ws_fixture("");
        let flags = nio_mated::workspace::triggers();
        flags.stock_watch_running.store(true, Ordering::SeqCst);
        flags.stock_watch_next_at.store(1_900_000_000_000, Ordering::SeqCst);
        flags.stock_watch_interval_sec.store(180, Ordering::SeqCst);
        *flags.stock_watch_schedule_detail.lock().unwrap() =
            Some("换电券 + 驾享券".to_string());

        let res = f.ws.serve(req("GET", "/api/fetch-log", "", vec![])).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["running"]["stock_watch"], true);
        assert_eq!(body["running"]["all"], true);
        assert_eq!(body["schedule"]["stock_watch"]["nextAt"], 1_900_000_000_000i64);
        assert_eq!(body["schedule"]["stock_watch"]["intervalSec"], 180);
        assert_eq!(body["schedule"]["stock_watch"]["detail"], "换电券 + 驾享券");

        // Sidecar configured: proxy response is patched with Rust state.
        let f2 = ws_fixture("");
        std::fs::write(
            f2.base.join("fetch-log.json"),
            json!([{"id": "1", "at": 5, "slot": "stock_watch", "level": "info", "message": "库存 · x", "detail": null}])
                .to_string(),
        )
        .unwrap();
        let res = f2.ws.serve(req("GET", "/api/fetch-log", "", vec![])).await;
        assert_eq!(res.status, 200);
        let body: Value = serde_json::from_slice(&res.body).unwrap();
        assert_eq!(body["running"]["stock_watch"], true);
        assert_eq!(body["running"]["all"], true);
        assert_eq!(body["schedule"]["stock_watch"]["intervalSec"], 180);
        assert_eq!(body["logs"][0]["message"], "库存 · x");
        assert_eq!(body["logCount"], 1);

        reset_stock_triggers();
        drop(_guard);
    });
}

#[test]
fn fetch_log_detail_truncates_large_raw_response_before_internal_post() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let _guard = rt.block_on(test_lock().lock());
    let _guard = _guard;
    rt.block_on(async {
        reset_stock_triggers();
        let big = Arc::new("x".repeat(900_000));
        let big_for_server = big.clone();
        let (api_url, _api_reqs, api_handle) = spawn_server(1, move |_, _| {
            (
                200,
                json!({
                    "code": 0,
                    "goodsMap": {
                        "goodsId": "g1",
                        "id": "g1",
                        "name": "换电券",
                        "stock": 1,
                        "stockStatus": 0,
                        "extra": big_for_server.as_str(),
                    }
                })
                .to_string(),
            )
        })
        .await;
        let env_content = format!(
            "NIO_STOCK_WATCH_URL={SWAP_URL}\nNIO_STOCK_WATCH_API_URL={api_url}/goodsDetail\nNIO_STOCK_WATCH_TOKEN=tok_fake_123\nNIO_STOCK_WATCH_COOKIE=\nNIO_STOCK_WATCH_POLL_SEC=\n"
        );
        let f = ws_fixture(&env_content);
        let res = f
            .ws
            .serve(req("POST", "/api/stock-watch/check", "id=swap", vec![]))
            .await;
        assert_eq!(res.status, 200);
        api_handle.await.unwrap();
        let file = f.base.join("fetch-log.json");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.len() < 3 * 1024 * 1024,
            "fetch-log detail must stay bounded, got {} bytes",
            text.len()
        );
        let logs = read_json(&file);
        let logs = logs.as_array().unwrap();
        assert_eq!(logs.len(), 2);
        let detail = &logs[1]["detail"];
        assert_eq!(detail["rawResponse"]["_truncated"], true);
        assert!(detail["rawResponse"]["originalSizeChars"]
            .as_u64()
            .is_some());
        assert!(detail["rawResponse"]["preview"].as_str().is_some());
        reset_stock_triggers();
        drop(_guard);
    });
}

/// The login of the shop goes along with every check, so nobody else may be asked.
#[tokio::test]
async fn a_redirect_is_not_followed() {
    let _guard = test_lock().lock().await;
    let (elsewhere, asked, server) = spawn_server(1, |_, _| (200, "{}".to_string())).await;
    let shop = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_url = format!("http://{}/goodsDetail", shop.local_addr().unwrap());
    let answer = tokio::spawn(async move {
        let (mut socket, _) = shop.accept().await.unwrap();
        read_request(&mut socket).await;
        let moved = format!(
            "HTTP/1.1 307 Moved\r\nLocation: {elsewhere}/take\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(moved.as_bytes()).await.unwrap();
    });
    let root = temp_root("redirect");
    let login = [
        ("NIO_STOCK_WATCH_API_URL", api_url.as_str()),
        ("NIO_STOCK_WATCH_TOKEN", "tok_fake_123"),
    ];
    let job = job_with(&root, &swap_env(&login), None);
    let state = run_stock_watch_check(&job, Some("swap"), false)
        .await
        .unwrap();
    answer.await.unwrap();
    assert_eq!(state.items[0].status, "error");
    assert!(asked.lock().unwrap().is_empty());
    server.abort();
    std::fs::remove_dir_all(root).unwrap();
}

/// It is there again during the quiet hours, and then one answer does not name the product.
#[tokio::test]
async fn an_alert_of_the_quiet_hours_survives_an_answer_without_the_product() {
    let _guard = test_lock().lock().await;
    let root = temp_root("quiet-untold");
    let queue = root.join("notices.json");
    let hour = nio_mated::change::now_ms() / 3_600_000 + 8;
    let (from, to) = ((hour - 1).rem_euclid(24), (hour + 2).rem_euclid(24));
    let quiet = format!("{from:02}:00-{to:02}:00");
    let check = async |quiet: &str, answer: HttpResponse| {
        let job = job_with(&root, &swap_env(&[("NIO_ALERT_QUIET", quiet)]), None);
        let transport = MockTransport::new(move |_, _| Ok(answer.clone()));
        let state = check_stock_watch_with(&transport, &job, Some("swap"), false).await;
        state.unwrap().items[0].alert
    };
    let untold = || http_body(200, r#"{"code":0}"#.to_string());
    check(&quiet, ok_body(goods_out_of_stock())).await;
    assert!(check(&quiet, ok_body(goods_in_stock("换电券"))).await);
    assert!(check(&quiet, untold()).await, "still to be told");
    assert!(!queue.exists());
    // Not while nobody knows whether it is there.
    check("", untold()).await;
    assert!(!queue.exists());
    assert!(!check("", ok_body(goods_in_stock("换电券"))).await);
    assert_eq!(read_json(&queue).as_array().unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn a_shop_that_cannot_be_reached_is_named_without_the_address() {
    let _guard = test_lock().lock().await;
    let root = temp_root("unreached");
    let login = [
        (
            "NIO_STOCK_WATCH_API_URL",
            "http://127.0.0.1:1/goodsDetail?key=secret",
        ),
        ("NIO_STOCK_WATCH_TOKEN", "tok_fake_123"),
    ];
    let job = job_with(&root, &swap_env(&login), None);
    let state = run_stock_watch_check(&job, Some("swap"), false)
        .await
        .unwrap();
    assert_eq!(
        state.items[0].error.as_deref(),
        Some("连不上 127.0.0.1，请检查运行 NIO Mate 的设备能否上网")
    );
    std::fs::remove_dir_all(root).unwrap();
}
