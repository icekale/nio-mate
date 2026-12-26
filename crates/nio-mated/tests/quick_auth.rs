use nio_api::{StoreWorkspace, WorkspaceHandler, WorkspaceRequest, WorkspaceScope};
use nio_mated::quick_auth::{apply_quick_auth, apply_slot_auth, QuickAuthContext};
use nio_mated::workspace::DaemonWorkspace;
use nio_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TOKEN_A: &str = "tok_aaaaaaaaaaaaaaaaaaaa";
const TOKEN_B: &str = "tok_bbbbbbbbbbbbbbbbbbbb";

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nio-qauth-{tag}-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn ctx_at(root: &Path, env_content: &str, docker: bool) -> QuickAuthContext {
    let data_dir = root.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(root.join("config.env"), env_content).unwrap();
    QuickAuthContext {
        data_dir,
        env_file: root.join("config.env"),
        sidecar_url: None,
        docker,
        login: None,
    }
}

fn env_map(ctx: &QuickAuthContext) -> std::collections::BTreeMap<String, String> {
    std::fs::read_to_string(&ctx.env_file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn har_entry(
    url: &str,
    method: &str,
    started: &str,
    token: Option<&str>,
    status: u16,
    body: &str,
) -> Value {
    let mut headers = vec![];
    if let Some(token) = token {
        headers.push(json!({"name": "Authorization", "value": format!("Bearer {token}")}));
    }
    json!({
        "startedDateTime": started,
        "request": {"url": url, "method": method, "headers": headers},
        "response": {"status": status, "content": {"text": body}},
    })
}

#[test]
fn har_apply_updates_tokens_urls_change_and_warns_on_older_url() {
    let root = temp_root("har");
    let ctx = ctx_at(
        &root,
        "NIO_CHECKIN_ACCESS_TOKEN=old-checkin-token\nNIO_JOURNEY_API_URL=https://icar.nio.com/api/1/vehicle/journey_merge/status?timestamp=1800000000\n",
        false,
    );
    let widget = "https://app.nio.com/app/api/icar/v2/widget/info?sign=w1&timestamp=1750000000";
    let status_tyre =
        "https://icar.nio.com/api/2/rvs/vehicle/V1/status?sign=s1&timestamp=1750000000";
    let status_long =
        "https://icar.nio.com/api/2/rvs/vehicle/V1/status?sign=s2&timestamp=1750000100";
    let journey =
        "https://icar.nio.com/api/1/vehicle/journey_merge/status?sign=j1&timestamp=1750000000";
    let daily = "https://icar.nio.com/api/1/vehicle/journeys/daily_data?sign=d1";
    let change = "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder?offset=0&limit=20&lastCursorCreateTime=123&lastCursorId=9&sign=c1";
    let har = json!({"log": {"entries": [
        har_entry(widget, "GET", "2026-06-01T00:00:00.000Z", Some(TOKEN_A), 200, "{}"),
        har_entry(status_tyre, "GET", "2026-06-01T00:30:00.000Z", Some(TOKEN_B), 200, "{\"tyre_status\":{\"fl\":1}}"),
        har_entry(status_long, "GET", "2026-06-01T01:30:00.000Z", None, 200, "{\"data\":{\"very_long_without_tyres\":123456789012345678901234567890}}"),
        har_entry(journey, "GET", "2026-06-01T01:00:00.000Z", None, 200, "{}"),
        har_entry(daily, "GET", "2026-06-01T01:10:00.000Z", None, 200, "{}"),
        har_entry(change, "POST", "2026-06-01T01:20:00.000Z", None, 200, "{}"),
    ]}});
    let result = apply_quick_auth(&har.to_string(), &ctx);
    assert!(result.ok);
    assert!(result.token_updated);
    assert_eq!(result.power, None);
    assert_eq!(
        result.updated,
        vec!["车况 widget", "车况整包", "当日里程", "换电订单列表"]
    );
    assert_eq!(
        result.warnings,
        vec!["最近行程：抓包比现有地址旧，保留现有地址"]
    );
    let env = env_map(&ctx);
    assert_eq!(env["NIO_VEHICLE_ACCESS_TOKEN"], TOKEN_B);
    assert_eq!(env["NIO_CHANGE_ACCESS_TOKEN"], TOKEN_B);
    assert_eq!(env["NIO_VEHICLE_EXTRA_TOKEN"], TOKEN_B);
    assert_eq!(env["NIO_CHECKIN_ACCESS_TOKEN"], TOKEN_B);
    assert_eq!(env["NIO_VEHICLE_API_URL"], widget);
    assert_eq!(env["NIO_VEHICLE_STATUS_URL"], status_tyre);
    assert_eq!(
        env["NIO_JOURNEY_API_URL"],
        "https://icar.nio.com/api/1/vehicle/journey_merge/status?timestamp=1800000000"
    );
    assert_eq!(env["NIO_DAILY_API_URL"], daily);
    assert_eq!(
        env["NIO_CHANGE_API_URL"],
        "https://gateway-front-external.nio.com/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder?sign=c1"
    );
    assert_eq!(env["NIO_CHANGE_API_MODE"], "cursor");
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn har_power_import_merges_power_json_without_spot_location() {
    let root = temp_root("power");
    let ctx = ctx_at(&root, "", false);
    let spot = "https://ev.nio.com/app/powerhome/entrance?sign=e1";
    let realtime = "https://ev.nio.com/app/powerhome/realtime/status?sign=r1";
    let services = "https://ev.nio.com/app/powerhome/NPC-abc123/charge/services?sign=s1";
    let daily = "https://ev.nio.com/app/powerhome/NPC-abc123/statistics/daily?sign=m1";
    let entrance_body = json!({"result_code": "success", "data": {"spots": [{
        "name": "充电桩A", "model": "M1", "is_online": true, "charging_mode": 2,
        "share_info": {"share_state": "shared"}, "address": "secret-street", "lon": 121.1, "serial": "SN001"
    }]}});
    let services_body = json!({"result_code": "success", "data": {"services": [
        {"order_id": "o1", "display_consume_power": 12.5, "consume_power": 9, "start_time": 1780279000000i64, "status": "done"},
        {"order_id": "o2", "consume_power": 7, "start_time": 1780278000000i64, "charge_duration": 60},
    ]}});
    let daily_body = json!({"result_code": "success", "data": {
        "statistic_summary": {"start_time": 1780272000000i64, "total_charging_times": 3, "total_real_charge_kwh": 20.5},
        "statistic_reports": [
            {"date": "2026-06-02", "charging_times": 2, "real_charge_kwh": 15},
            {"date": "2026-06-01", "charging_times": 1, "real_charge_kwh": 5.5},
        ]
    }});
    let har = json!({"log": {"entries": [
        har_entry(spot, "GET", "2026-06-01T00:00:00.000Z", None, 200, &entrance_body.to_string()),
        har_entry(realtime, "GET", "2026-06-01T00:10:00.000Z", None, 200, "{\"result_code\":\"success\",\"data\":{\"effective_state\":\"idle\",\"effective_state_desc\":\"空闲\"}}"),
        har_entry(services, "GET", "2026-06-01T02:00:00.000Z", None, 200, &services_body.to_string()),
        har_entry(daily, "GET", "2026-06-01T01:00:00.000Z", None, 200, &daily_body.to_string()),
        har_entry("https://ev.nio.com/app/powerhome/entrance", "GET", "2026-06-01T03:00:00.000Z", None, 500, "{\"result_code\":\"success\",\"data\":{\"spots\":[{\"name\":\"bad\"}]}}"),
    ]}});
    let result = apply_quick_auth(&har.to_string(), &ctx);
    assert!(result.ok);
    assert_eq!(
        result.power.as_deref(),
        Some("充电桩 · 实时状态 · 充电记录 2 条 · 月统计 1 个月")
    );
    let power: Value =
        serde_json::from_str(&std::fs::read_to_string(ctx.data_dir.join("power.json")).unwrap())
            .unwrap();
    assert_eq!(power["spot"]["name"], "充电桩A");
    assert_eq!(power["spot"]["charging_mode"], 2);
    assert_eq!(power["spot"]["share_state"], "shared");
    assert_eq!(power["spot"]["at"], 1780272000000i64);
    assert!(power["spot"].get("address").is_none());
    assert!(power["spot"].get("lon").is_none());
    assert!(power["spot"].get("serial").is_none());
    assert_eq!(power["realtime"]["effective_state"], "idle");
    assert_eq!(power["services"][0]["order_id"], "o1");
    assert_eq!(power["services"][0]["consume_power"], 12.5);
    assert_eq!(power["services"][1]["order_id"], "o2");
    assert_eq!(power["services"][1]["consume_power"], 7);
    assert_eq!(power["months"]["2026-06"]["total_charging_times"], 3);
    assert_eq!(
        power["months"]["2026-06"]["reports"][0]["date"],
        "2026-06-01"
    );
    // Latest successful power entry: services at 02:00Z.
    assert_eq!(power["capturedAt"], 1780279200000i64);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn raw_text_token_url_and_timestamp_warning_and_aggr_cleanup() {
    let root = temp_root("raw");
    let ctx = ctx_at(&root, "", false);
    let token = "tok_raw_1234567890abcdef";
    let url = "https://app.nio.com/app/api/icar/v2/widget/info?sign=abc&timestamp=1750000000";
    let result = apply_quick_auth(&format!("Bearer {token}\n{url}"), &ctx);
    assert!(result.ok);
    assert!(result.token_updated);
    assert_eq!(result.updated, vec!["车况 widget"]);
    assert!(result.warnings.is_empty());
    let env = env_map(&ctx);
    assert_eq!(env["NIO_VEHICLE_ACCESS_TOKEN"], token);
    assert_eq!(env["NIO_VEHICLE_API_URL"], url);
    assert!(!env.contains_key("NIO_CHECKIN_ACCESS_TOKEN"));

    // Timestamp-only warning and bare token.
    let before = env_map(&ctx);
    let warned = apply_quick_auth("hello world", &ctx);
    assert!(!warned.ok);
    assert_eq!(warned.warnings, vec!["没有找到 Bearer Token，Token 未更新"]);
    let ts_only = apply_quick_auth(&format!("Bearer {token}\ntimestamp"), &ctx);
    assert!(ts_only.ok);
    assert_eq!(
        ts_only.warnings,
        vec![
            "单独的时间戳用不上：sign 按每条接口单独计算，需要整条 URL；Token 已足够刷新车况和换电"
        ]
    );
    assert_eq!(before, env_map(&ctx));

    // Raw mode /aggr/orders cleanup.
    let root2 = temp_root("aggr");
    let ctx2 = ctx_at(
        &root2,
        "NIO_CHANGE_API_MODE=raw\nNIO_CHANGE_API_URL=https://gateway-front-external.nio.com/moat/100/api/v1/aggr/orders?sign=x\n",
        false,
    );
    let cleaned = apply_quick_auth(&format!("Bearer {token}"), &ctx2);
    assert!(cleaned.ok);
    assert_eq!(cleaned.updated, vec!["换电订单改为翻到底"]);
    let env2 = env_map(&ctx2);
    assert_eq!(env2["NIO_CHANGE_API_URL"], "");
    assert_eq!(env2["NIO_CHANGE_API_MODE"], "cursor");
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&root2).unwrap();
}

#[test]
fn slot_auth_handles_mismatch_token_only_change_and_docker() {
    let root = temp_root("slot");
    let ctx = ctx_at(&root, "", false);
    let token = "tok_tokenonly_1234567890ab";
    let unknown = apply_slot_auth("nope", "", "", &ctx);
    assert!(!unknown.ok);
    assert_eq!(unknown.warnings, vec!["请先选中要更新的接口"]);

    let mismatch = apply_slot_auth(
        "widget",
        "https://icar.nio.com/api/1/vehicle/journeys/daily_data?sign=x",
        "",
        &ctx,
    );
    assert!(!mismatch.ok);
    assert_eq!(
        mismatch.warnings,
        vec![
            "这不是车况 widget的地址。上面要找的是 GET https://app.nio.com/app/api/icar/v2/widget/info",
            "完整地址贴在上面，Bearer Token 贴在下面",
        ]
    );

    let token_only = apply_slot_auth("widget", "", &format!("Bearer {token}"), &ctx);
    assert!(token_only.ok);
    assert!(token_only.token_updated);
    assert!(token_only.updated.is_empty());
    assert_eq!(
        token_only.warnings,
        vec!["车况 widget如果是签名失效，还要把这条的完整地址贴在上面"]
    );

    let checkin_empty = apply_slot_auth("checkin", "", "", &ctx);
    assert!(!checkin_empty.ok);
    assert_eq!(
        checkin_empty.warnings,
        vec!["这条只需要把 Bearer Token 贴在下面"]
    );

    let change_url = "https://gateway-front-external.nio.com/moat/100/api/v1/otd/car/ext/general/serviceOrder/getTabOrder?offset=0&limit=20&lastCursorId=5&sign=abc";
    let changed = apply_slot_auth("change", change_url, "", &ctx);
    assert!(changed.ok);
    assert!(!changed.token_updated);
    assert_eq!(changed.updated, vec!["换电订单"]);
    assert!(changed.warnings.is_empty());
    let env = env_map(&ctx);
    assert_eq!(
        env["NIO_CHANGE_API_URL"],
        "https://gateway-front-external.nio.com/moat/100/api/v1/otd/car/ext/general/serviceOrder/getTabOrder?sign=abc"
    );
    assert_eq!(env["NIO_CHANGE_API_MODE"], "cursor");

    // Docker mode ignores tokens.
    let root2 = temp_root("docker");
    let docker = ctx_at(&root2, "", true);
    let widget_url = "https://app.nio.com/app/api/icar/v2/widget/info?sign=w&timestamp=1750000000";
    let res = apply_slot_auth("widget", widget_url, &format!("Bearer {token}"), &docker);
    assert!(res.ok);
    assert!(!res.token_updated);
    assert_eq!(res.updated, vec!["车况 widget"]);
    assert!(res.warnings.is_empty());
    let env2 = env_map(&docker);
    assert_eq!(env2["NIO_VEHICLE_API_URL"], widget_url);
    assert!(!env2.contains_key("NIO_VEHICLE_ACCESS_TOKEN"));
    let har = json!({"log": {"entries": [
        har_entry("https://app.nio.com/app/api/other?x=1", "GET", "2026-06-01T00:00:00Z", Some(token), 200, "{}"),
    ]}});
    let quick = apply_quick_auth(&har.to_string(), &docker);
    assert!(!quick.ok);
    assert!(quick.warnings.is_empty());
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&root2).unwrap();
}

struct Fixture {
    root: PathBuf,
    base: PathBuf,
    env_file: PathBuf,
    ws: DaemonWorkspace,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture() -> Fixture {
    let root = temp_root("http");
    let base = root.join("data");
    std::fs::create_dir_all(&base).unwrap();
    let env_file = root.join("config.env");
    std::fs::write(&env_file, "NIO_CHANGE_API_MODE=raw\n").unwrap();
    let store = Store::open_file(&base.join("nio-mate.db")).unwrap();
    let mut ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(StoreWorkspace::new(store, "p", "v")),
        env_file.clone(),
        root.join("card-layout.json"),
        base.clone(),
    );
    ws.sidecar_url = None;
    Fixture {
        root,
        base,
        env_file,
        ws,
    }
}

async fn call(
    ws: &DaemonWorkspace,
    method: &str,
    path: &str,
    body: &str,
    scope: Option<WorkspaceScope>,
) -> (u16, Value) {
    let res = ws
        .serve(WorkspaceRequest {
            method: method.into(),
            path: path.into(),
            query: String::new(),
            headers: vec![],
            body: body.as_bytes().to_vec(),
            scope,
        })
        .await;
    let value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
    (res.status, value)
}

#[tokio::test]
async fn auth_slots_http_snapshot_is_scoped_and_tolerant() {
    let f = fixture();
    let (status, body) = call(&f.ws, "GET", "/api/auth-slots", "", None).await;
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    let slots = body["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 6);
    let ids: Vec<&str> = slots.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["widget", "status", "journey", "daily", "change", "checkin"]
    );
    assert_eq!(slots[0]["label"], "车况 widget");
    assert_eq!(slots[0]["method"], "GET");
    assert_eq!(
        slots[0]["address"],
        "https://app.nio.com/app/api/icar/v2/widget/info"
    );
    assert_eq!(slots[0]["needsUrl"], true);
    assert_eq!(slots[0]["ok"], Value::Null);
    assert_eq!(slots[0]["kind"], Value::Null);
    assert_eq!(slots[0]["at"], Value::Null);

    std::fs::write(
        f.base.join("auth-slots.json"),
        serde_json::to_string(&json!({
            "widget": {"ok": false, "kind": "sign", "at": 111},
            "change": {"ok": true, "kind": null, "at": 222},
        }))
        .unwrap(),
    )
    .unwrap();
    let (_, body) = call(&f.ws, "GET", "/api/auth-slots", "", None).await;
    assert_eq!(body["slots"][0]["ok"], false);
    assert_eq!(body["slots"][0]["kind"], "sign");
    assert_eq!(body["slots"][0]["at"], 111);
    assert_eq!(body["slots"][4]["ok"], true);
    assert_eq!(body["slots"][4]["kind"], Value::Null);
    assert_eq!(body["slots"][4]["at"], 222);
    assert_eq!(body["slots"][1]["ok"], Value::Null);

    // Scope isolation: profile/vehicle directory has its own snapshot.
    let scoped = f.root.join("profiles").join("p").join("v");
    std::fs::create_dir_all(&scoped).unwrap();
    std::fs::write(
        scoped.join("auth-slots.json"),
        serde_json::to_string(&json!({"daily": {"ok": true, "kind": null, "at": 999}})).unwrap(),
    )
    .unwrap();
    let scope = Some(WorkspaceScope {
        profile: "p".into(),
        vehicle_id: Some("v".into()),
        cars: vec![],
        login: None,
    });
    let (_, body) = call(&f.ws, "GET", "/api/auth-slots", "", scope).await;
    assert_eq!(body["slots"][3]["ok"], true);
    assert_eq!(body["slots"][3]["at"], 999);
    assert_eq!(body["slots"][0]["ok"], Value::Null);

    // Corrupt snapshot falls back to all-null slots.
    std::fs::write(f.base.join("auth-slots.json"), "{not json").unwrap();
    let (_, body) = call(&f.ws, "GET", "/api/auth-slots", "", None).await;
    assert_eq!(body["slots"][0]["ok"], Value::Null);
    assert_eq!(body["slots"][4]["ok"], Value::Null);
}

async fn quick_auth_http_handles_errors_and_success_inner() {
    let f = fixture();
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", "{}", None).await;
    assert_eq!(status, 400);
    assert_eq!(body["ok"], false);
    assert_eq!(
        body["error"],
        "请先选中失效的接口，再填写地址和 Bearer Token"
    );

    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", "{oops", None).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"], "请求格式不对");

    let (status, body) = call(
        &f.ws,
        "POST",
        "/api/quick-auth",
        r#"{"slot":"widget","url":"not-a-url","token":""}"#,
        None,
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(body["error"], "完整地址贴在上面，Bearer Token 贴在下面");
    assert_eq!(body["result"]["ok"], false);
    assert_eq!(body["result"]["updated"], json!([]));

    let token = "tok_http_1234567890abcdef";
    let url = "https://app.nio.com/app/api/icar/v2/widget/info?sign=abc&timestamp=1750000000";
    let payload = json!({"slot": "widget", "url": url, "token": format!("Bearer {token}")});
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", &payload.to_string(), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["ok"], true);
    assert_eq!(body["result"]["ok"], true);
    assert_eq!(body["result"]["tokenUpdated"], true);
    assert_eq!(body["result"]["updated"], json!(["车况 widget"]));
    assert_eq!(body["result"]["power"], Value::Null);
    assert_eq!(body["result"]["warnings"], json!([]));
    assert_eq!(body["runs"]["vehicle"], "车辆轮询未启动");
    assert_eq!(
        body["runs"]["change"],
        "未配置换电 API，且 data/change.json 不存在"
    );

    let env = std::fs::read_to_string(&f.env_file).unwrap();
    assert!(env.contains(&format!("NIO_VEHICLE_API_URL={url}")));
    assert!(env.contains(&format!("NIO_VEHICLE_ACCESS_TOKEN={token}")));
    assert!(env.contains(&format!("NIO_CHANGE_ACCESS_TOKEN={token}")));
    assert!(env.contains(&format!("NIO_VEHICLE_EXTRA_TOKEN={token}")));
    assert!(!env.contains("NIO_CHECKIN_ACCESS_TOKEN"));
    assert!(env.contains("NIO_CHANGE_API_MODE=raw"));

    // GET/HEAD on quick-auth fall through as 404 like Node; other methods are 405.
    let (status, body) = call(&f.ws, "GET", "/api/quick-auth", "", None).await;
    assert_eq!(status, 404);
    assert_eq!(body["error"], "not_found");
    let (status, body) = call(&f.ws, "PUT", "/api/quick-auth", "{}", None).await;
    assert_eq!(status, 405);
    assert_eq!(body["error"], "method_not_allowed");
    let (status, body) = call(&f.ws, "POST", "/api/auth-slots", "{}", None).await;
    assert_eq!(status, 405);
    assert_eq!(body["error"], "method_not_allowed");

    // Non-object JSON behaves like JS property access: arrays have no fields -> selection error.
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", "[]", None).await;
    assert_eq!(status, 400);
    assert_eq!(
        body["error"],
        "请先选中失效的接口，再填写地址和 Bearer Token"
    );

    // Body limit: over 1MB is rejected before parsing.
    let huge = "x".repeat(1024 * 1024 + 1);
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", &huge, None).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"], "请求格式不对");
}

/// Change runs share one process-wide single-flight lock; serialise HTTP-trigger tests.
fn change_flight_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

#[test]
fn quick_auth_http_handles_errors_and_success() {
    let _guard = change_flight_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(quick_auth_http_handles_errors_and_success_inner());
}

#[test]
fn har_requires_explicit_method_decodes_base64_and_raw_urls_last_wins() {
    use base64::Engine;

    let root = temp_root("harmethod");
    let ctx = ctx_at(&root, "", false);
    let token = "tok_harmethod_1234567890";
    let widget = "https://app.nio.com/app/api/icar/v2/widget/info?sign=w&timestamp=1750000000";
    let status_url =
        "https://icar.nio.com/api/1/vehicle/rvs/vehicle/abc/status?sign=s&timestamp=1750000001";
    let encoded = base64::engine::general_purpose::STANDARD.encode(
        serde_json::to_vec(&json!({"vehicle_status": {"soc": 55}, "tyre_status": {"fl": 2.4}}))
            .unwrap(),
    );
    let har = json!({"log": {"entries": [
        // Missing request.method: must NOT be treated as GET.
        {
            "startedDateTime": "2026-06-01T00:00:00Z",
            "request": {"url": widget, "headers": [{"name": "Authorization", "value": format!("Bearer {token}")}]},
            "response": {"status": 200, "content": {"text": "{}"}},
        },
        // Base64-encoded status response with explicit GET.
        {
            "startedDateTime": "2026-06-01T00:01:00Z",
            "request": {"url": status_url, "method": "GET", "headers": []},
            "response": {"status": 200, "content": {"text": encoded, "encoding": "base64"}},
        },
        // POST on a GET target: not a candidate.
        har_entry(widget, "POST", "2026-06-01T00:02:00Z", None, 200, "{}"),
    ]}});
    let result = apply_quick_auth(&har.to_string(), &ctx);
    assert!(result.ok);
    assert_eq!(result.updated, vec!["车况整包"]);
    let env = env_map(&ctx);
    assert_eq!(env["NIO_VEHICLE_STATUS_URL"], status_url);
    assert!(!env.contains_key("NIO_VEHICLE_API_URL"));
    assert_eq!(env["NIO_VEHICLE_ACCESS_TOKEN"], token);
    std::fs::remove_dir_all(&root).unwrap();

    // Raw text with two widget URLs: the last one wins.
    let root2 = temp_root("rawtwo");
    let ctx2 = ctx_at(&root2, "", false);
    let first = "https://app.nio.com/app/api/icar/v2/widget/info?sign=first&timestamp=1750000000";
    let second = "https://app.nio.com/app/api/icar/v2/widget/info?sign=second&timestamp=1750000100";
    let res = apply_quick_auth(
        &format!(
            "Bearer {token}
{first}
{second}"
        ),
        &ctx2,
    );
    assert!(res.ok);
    let env2 = env_map(&ctx2);
    assert_eq!(env2["NIO_VEHICLE_API_URL"], second);
    std::fs::remove_dir_all(&root2).unwrap();
}

#[test]
fn slot_auth_checkin_updates_existing_checkin_token_and_power_empty_notes_not_ok() {
    let root = temp_root("checkin");
    let ctx = ctx_at(&root, "NIO_CHECKIN_ACCESS_TOKEN=old-checkin\n", false);
    let token = "tok_checkin_1234567890abcd";
    let res = apply_slot_auth("checkin", "", &format!("Bearer {token}"), &ctx);
    assert!(res.ok);
    assert!(res.token_updated);
    assert!(res.updated.is_empty());
    assert!(res.warnings.is_empty());
    let env = env_map(&ctx);
    assert_eq!(env["NIO_CHECKIN_ACCESS_TOKEN"], token);
    assert_eq!(env["NIO_VEHICLE_ACCESS_TOKEN"], token);
    assert_eq!(env["NIO_CHANGE_ACCESS_TOKEN"], token);
    assert_eq!(env["NIO_VEHICLE_EXTRA_TOKEN"], token);
    std::fs::remove_dir_all(&root).unwrap();

    // Without an existing checkin token, the checkin key is left untouched.
    let root3 = temp_root("checkinunset");
    let ctx3 = ctx_at(&root3, "", false);
    let res3 = apply_slot_auth("checkin", "", &format!("Bearer {token}"), &ctx3);
    assert!(res3.ok);
    let env3 = env_map(&ctx3);
    assert!(!env3.contains_key("NIO_CHECKIN_ACCESS_TOKEN"));
    assert_eq!(env3["NIO_VEHICLE_ACCESS_TOKEN"], token);
    std::fs::remove_dir_all(&root3).unwrap();

    // Power entry with valid payload but no recognised sub-path yields empty notes -> not ok.
    let root2 = temp_root("emptypower");
    let ctx2 = ctx_at(&root2, "", false);
    let har = json!({"log": {"entries": [
        har_entry(
            "https://ev.nio.com/app/powerhome/unknown/path",
            "GET",
            "2026-06-01T00:00:00Z",
            None,
            200,
            r#"{"result_code":"success","data":{}}"#,
        ),
    ]}});
    let res = apply_quick_auth(&har.to_string(), &ctx2);
    assert!(!res.ok);
    assert_eq!(res.power.as_deref(), Some(""));
    assert_eq!(res.warnings, vec!["没有找到 Bearer Token，Token 未更新"]);
    std::fs::remove_dir_all(&root2).unwrap();
}

#[test]
fn power_import_caps_services_sorts_desc_and_uses_shanghai_month_key() {
    let root = temp_root("powercap");
    let ctx = ctx_at(&root, "", false);
    let services_url = "https://ev.nio.com/app/powerhome/NPC-x/charge/services";
    let mut list = Vec::new();
    for i in 0..510 {
        list.push(json!({"order_id": format!("o{i:04}"), "consume_power": i, "start_time": 1_780_000_000_000i64 + i * 1000}));
    }
    // 2026-05-31T16:30:00Z is 2026-06-01 00:30 in Shanghai -> month key 2026-06.
    let daily_body = json!({"result_code": "success", "data": {
        "statistic_summary": {"start_time": 1780245000000i64, "total_charging_times": 1},
        "statistic_reports": [],
    }});
    let services_body = json!({"result_code": "success", "data": {"services": list}});
    let har = json!({"log": {"entries": [
        har_entry(services_url, "GET", "2026-05-31T16:00:00Z", None, 200, &services_body.to_string()),
        har_entry(
            "https://ev.nio.com/app/powerhome/NPC-x/statistics/daily",
            "GET",
            "2026-05-31T16:40:00Z",
            None,
            200,
            &daily_body.to_string(),
        ),
    ]}});
    let res = apply_quick_auth(&har.to_string(), &ctx);
    assert!(res.ok);
    assert_eq!(
        res.power.as_deref(),
        Some("充电记录 510 条 · 月统计 1 个月")
    );
    let power: Value =
        serde_json::from_str(&std::fs::read_to_string(ctx.data_dir.join("power.json")).unwrap())
            .unwrap();
    let services = power["services"].as_array().unwrap();
    assert_eq!(services.len(), 500);
    assert_eq!(services[0]["order_id"], "o0509");
    assert_eq!(services[499]["order_id"], "o0010");
    assert!(power["months"].get("2026-06").is_some());
    assert!(power["months"].get("2026-05").is_none());
    assert_eq!(power["months"]["2026-06"]["total_charging_times"], 1);
    std::fs::remove_dir_all(&root).unwrap();
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> (String, String) {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let n = socket.read(&mut chunk).await.unwrap();
        if n == 0 {
            break buf.len();
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let content_length = head
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key.eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_length {
        let n = socket.read(&mut chunk).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..header_end + content_length]).to_string();
    (head, body)
}

async fn spawn_mock_sidecar(
    responses: Vec<(u16, &'static str)>,
) -> (String, tokio::task::JoinHandle<Vec<(String, String)>>) {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        let mut captured = Vec::new();
        for (status, body) in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            captured.push(read_http_request(&mut socket).await);
            let response = format!(
                "HTTP/1.1 {status} ERR\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        captured
    });
    (format!("http://127.0.0.1:{port}"), handle)
}

async fn quick_auth_http_triggers_sidecar_fetch_log_and_rust_change_run_inner() {
    let mut f = fixture();
    let (sidecar, mock) = spawn_mock_sidecar(vec![(200, r#"{"ok":true}"#)]).await;
    f.ws.sidecar_url = Some(sidecar);
    let token = "tok_sidecar_1234567890abc";
    let url = "https://app.nio.com/app/api/icar/v2/widget/info?sign=abc&timestamp=1750000000";
    let payload = json!({"slot": "widget", "url": url, "token": format!("Bearer {token}")});

    // 未配置换电 API 且没有 change.json：直接运行 Rust 换电拉取并回报真实错误。
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", &payload.to_string(), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["runs"]["vehicle"], "车辆轮询未启动");
    assert_eq!(
        body["runs"]["change"],
        "未配置换电 API，且 data/change.json 不存在"
    );

    // 有 change.json 后保留旧数据并成功返回。
    std::fs::write(
        f.base.join("change.json"),
        r#"{"resultCode":"0000","resultData":{"data":[],"hasMore":false}}"#,
    )
    .unwrap();
    let (status, body) = call(&f.ws, "POST", "/api/quick-auth", &payload.to_string(), None).await;
    assert_eq!(status, 200);
    assert_eq!(body["runs"]["change"], "ok");

    let sidecar_wait = tokio::time::timeout(std::time::Duration::from_millis(300), mock).await;
    assert!(
        sidecar_wait.is_err(),
        "sidecar must not receive fetch-log posts"
    );
    let entries = serde_json::from_str::<Value>(
        &std::fs::read_to_string(f.base.join("fetch-log.json")).unwrap(),
    )
    .unwrap();
    let entries = entries.as_array().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0]["slot"], "vehicle");
    assert_eq!(entries[0]["message"], "快速更新 · Token · 车况 widget");
    assert_eq!(entries[1]["slot"], "change");
    assert_eq!(entries[1]["level"], "error");
    assert_eq!(entries[2]["slot"], "vehicle");
    assert_eq!(entries[2]["message"], "快速更新 · Token · 车况 widget");
    assert_eq!(entries[3]["slot"], "change");
    assert_eq!(
        entries[3]["message"],
        "未配置换电 API，保留当前 change.json"
    );
}

#[test]
fn quick_auth_http_triggers_sidecar_fetch_log_and_rust_change_run() {
    let _guard = change_flight_lock();
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(quick_auth_http_triggers_sidecar_fetch_log_and_rust_change_run_inner());
}
