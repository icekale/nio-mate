use nio_auth::{SessionMachine, WebLogin};
use nio_fetch::*;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Mutex;

struct MockTransport {
    responses: Mutex<Vec<HttpResponse>>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl Transport for MockTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        self.requests.lock().unwrap().push(request);
        Ok(self.responses.lock().unwrap().remove(0))
    }
}

struct MockRenewer {
    result: Option<WebLogin>,
    calls: usize,
}

impl Renewer for MockRenewer {
    async fn renew(&mut self, _prior: &nio_auth::SavedLogin) -> Option<WebLogin> {
        self.calls += 1;
        self.result.clone()
    }
}

fn response(status: u16, payload: serde_json::Value) -> HttpResponse {
    HttpResponse {
        status,
        body: serde_json::to_vec(&payload).unwrap(),
    }
}

fn login() -> WebLogin {
    WebLogin {
        token: "test-session-token".into(),
        expires_at: None,
        user_id: "user-1".into(),
        partition: None,
    }
}

#[test]
fn fetch_with_session_signs_and_sends_bearer_without_cookie() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut machine = SessionMachine::new();
        machine.connect(&login(), 1_700_000_000_000);
        let transport = MockTransport {
            responses: Mutex::new(vec![
                response(200, json!({"result_code": "success"})),
                response(200, json!({"result_code": "0000"})),
            ]),
            requests: Mutex::new(vec![]),
        };
        let mut renewer = MockRenewer {
            result: None,
            calls: 0,
        };
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: 1_700_000_000_000,
        };

        let mut headers = BTreeMap::new();
        headers.insert("Cookie".into(), "session=secret".into());
        let (res, _) = client
            .fetch(
                widget_url("car-1").unwrap().as_str(),
                "GET",
                &headers,
                None,
                &mut renewer,
            )
            .await
            .unwrap();
        assert_eq!(res.status, 200);
        {
            let requests = transport.requests.lock().unwrap();
            let req = &requests[0];
            assert_eq!(
                req.url.origin().ascii_serialization(),
                "https://app.nio.com"
            );
            assert!(req
                .url
                .query_pairs()
                .any(|(k, v)| k == "sign" && v.len() == 32));
            assert_eq!(
                req.headers.get("Authorization").unwrap(),
                "Bearer test-session-token"
            );
            assert!(!req.headers.contains_key("Cookie"));
            assert!(req
                .headers
                .get("User-Agent")
                .unwrap()
                .starts_with("VehicleWidgetExtension/6.9.0 "));
        }

        let (res, _) = client
            .fetch(
                "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin",
                "POST",
                &BTreeMap::new(),
                Some("{}"),
                &mut renewer,
            )
            .await
            .unwrap();
        assert_eq!(res.status, 200);
        assert_eq!(
            transport.requests.lock().unwrap()[1]
                .url
                .query_pairs()
                .count(),
            0
        );
    });
}

#[test]
fn rejected_token_gets_one_renewal_and_retry() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut machine = SessionMachine::new();
        machine.connect(&login(), 1_700_000_000_000);
        let transport = MockTransport {
            responses: Mutex::new(vec![
                response(401, json!({"result_code": "token_expired"})),
                response(200, json!({"result_code": "success"})),
            ]),
            requests: Mutex::new(vec![]),
        };
        let mut renewer = MockRenewer {
            result: Some(WebLogin {
                token: "renewed-token".into(),
                ..login()
            }),
            calls: 0,
        };
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: 1_700_000_000_000,
        };
        let (res, _) = client
            .fetch(
                vehicle_url("car-1").unwrap().as_str(),
                "GET",
                &BTreeMap::new(),
                None,
                &mut renewer,
            )
            .await
            .unwrap();
        assert_eq!(res.status, 200);
        assert_eq!(renewer.calls, 1);
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].headers.get("Authorization").unwrap(),
            "Bearer test-session-token"
        );
        assert_eq!(
            requests[1].headers.get("Authorization").unwrap(),
            "Bearer renewed-token"
        );
        assert!(requests[1].url.query_pairs().any(|(k, v)| k == "sign"
            && v != requests[0]
                .url
                .query_pairs()
                .find(|(k, _)| k == "sign")
                .unwrap()
                .1));
    });
}

#[test]
fn unsupported_urls_never_call_transport() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut machine = SessionMachine::new();
        machine.connect(&login(), 1_700_000_000_000);
        let transport = MockTransport {
            responses: Mutex::new(vec![]),
            requests: Mutex::new(vec![]),
        };
        let mut renewer = MockRenewer {
            result: None,
            calls: 0,
        };
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: 1_700_000_000_000,
        };
        let err = client
            .fetch(
                "https://example.org/status",
                "GET",
                &BTreeMap::new(),
                None,
                &mut renewer,
            )
            .await
            .unwrap_err();
        assert!(err.message.contains("不支持蔚来账号授权"));
        assert!(transport.requests.lock().unwrap().is_empty());
    });
}

#[test]
fn poll_intervals_follow_driving_day_night_and_fota() {
    let mut env = BTreeMap::from([("NIO_DRIVE_TRACKING".to_string(), "0".to_string())]);
    // 2026-12-25 10:00 Shanghai = 02:00 UTC.
    let day_now = 1_798_164_000_000;
    let night_now = day_now + 12 * 3_600_000;
    assert_eq!(
        vehicle_poll_info(&env, None, None, day_now, 8 * 3_600_000).reason,
        "day"
    );
    assert_eq!(
        vehicle_poll_info(&env, None, None, day_now, 8 * 3_600_000).interval_sec,
        1800
    );
    assert_eq!(
        vehicle_poll_info(&env, None, None, night_now, 8 * 3_600_000).reason,
        "night"
    );
    assert_eq!(
        vehicle_poll_info(&env, Some(1), None, night_now, 8 * 3_600_000).interval_sec,
        900
    );
    assert_eq!(
        vehicle_poll_info(&env, None, Some(2), day_now, 8 * 3_600_000).interval_sec,
        120
    );
    assert_eq!(parse_poll_sec(Some("5"), 900), 15);
    assert_eq!(parse_poll_sec(Some("abc"), 900), 900);
    env.insert("NIO_VEHICLE_POLL_DAY_SEC".into(), "600".into());
    assert_eq!(
        vehicle_poll_info(&env, None, None, day_now, 8 * 3_600_000).interval_sec,
        600
    );
    assert_eq!(min_vehicle_poll_sec(&env), 600);
    assert_eq!(change_poll_interval_sec(&env), 86400);
    assert_eq!(
        remaining_poll_sec(Some(day_now - 1000), 600, day_now),
        Some(599)
    );
    assert_eq!(
        remaining_poll_sec(Some(day_now - 601_000), 600, day_now),
        None
    );
}

#[test]
fn drive_tracking_shortens_long_intervals_only() {
    let offset = 8 * 3_600_000;
    let day_now = 1_798_164_000_000;
    let sec = |env: &BTreeMap<String, String>, state| {
        vehicle_poll_info(env, state, None, day_now, offset).interval_sec
    };
    // Desktop installs carry the old 900 s driving default in config.env.
    let mut env = BTreeMap::from([(
        "NIO_VEHICLE_POLL_DRIVING_SEC".to_string(),
        "900".to_string(),
    )]);
    assert_eq!(sec(&env, Some(1)), 60);
    assert_eq!(sec(&env, Some(2)), 300);
    env.insert("NIO_VEHICLE_POLL_DAY_SEC".into(), "120".into());
    assert_eq!(
        sec(&env, Some(2)),
        120,
        "a shorter configured interval wins"
    );
    env.insert("NIO_DRIVE_TRACKING".into(), "0".into());
    assert_eq!(sec(&env, Some(1)), 900);
}

#[test]
fn firefly_requests_are_signed_with_its_own_app_id_and_secret() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let mut machine = SessionMachine::new();
        let mut saved = machine.connect(&login(), 1_700_000_000_000);
        saved.brand = nio_auth::Brand::Firefly;
        machine.restore(Some(saved), 1_700_000_000_000);
        let transport = MockTransport {
            responses: Mutex::new(vec![
                response(200, json!({"result_code": "success"})),
                response(200, json!({"result_code": "success"})),
            ]),
            requests: Mutex::new(vec![]),
        };
        let mut renewer = MockRenewer {
            result: None,
            calls: 0,
        };
        let mut client = SessionClient {
            machine: &mut machine,
            transport: &transport,
            now_ms: 1_700_000_000_000,
        };
        for url in [firefly_car_list_url("7"), firefly_vehicle_url("car-1")] {
            let url = url.unwrap();
            assert_eq!(url.host_str(), Some("icar.firefly.com.cn"));
            client
                .fetch(url.as_str(), "GET", &BTreeMap::new(), None, &mut renewer)
                .await
                .unwrap();
        }
        let requests = transport.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for request in requests.iter() {
            let q: std::collections::HashMap<_, _> = request.url.query_pairs().collect();
            assert_eq!(q.get("app_id").map(|v| v.as_ref()), Some("101987"));
            assert_eq!(q.get("app_ver").map(|v| v.as_ref()), Some("2.11.0"));
            assert_eq!(q.get("hash_type").map(|v| v.as_ref()), Some("sha256"));
            assert!(q.contains_key("sign"));
            assert_eq!(
                request.headers.get("User-Agent").map(String::as_str),
                Some(nio_fetch::FIREFLY_USER_AGENT)
            );
        }
    });
}

/// A server on this computer that treats every connection with `answer`.
async fn server<F>(answer: impl Fn(tokio::net::TcpStream) -> F + Send + 'static) -> u16
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer(stream));
        }
    });
    port
}

#[tokio::test]
async fn a_failed_request_names_the_server_and_nothing_else_of_the_address() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let silent = server(|stream| async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        drop(stream);
    })
    .await;
    let broken = server(|mut stream| async move {
        let _ = stream.read(&mut [0; 4096]).await;
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhalf")
            .await;
    })
    .await;
    let transport = ReqwestTransport::with_timeout(std::time::Duration::from_secs(1)).unwrap();
    for (port, words) in [
        (1, "连不上 127.0.0.1，请检查运行 NIO Mate 的设备能否上网"),
        (silent, "127.0.0.1 没有及时回应，请检查网络或稍后再试"),
        (broken, "和 127.0.0.1 的连接中断，请检查网络或稍后再试"),
    ] {
        let request = HttpRequest {
            url: url::Url::parse(&format!("http://127.0.0.1:{port}/car-1?sign=secret")).unwrap(),
            method: "GET".into(),
            headers: BTreeMap::new(),
            body: None,
        };
        let message = transport.send(request).await.unwrap_err();
        assert_eq!(message, words);
        assert!(is_unreached(&message));
    }
    assert!(!is_unreached("签到 API HTTP 502"));
}
