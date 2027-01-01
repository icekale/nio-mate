use nio_fetch::*;
use serde_json::json;
use std::collections::BTreeMap;
use url::Url;

#[test]
fn signed_vehicle_get_matches_golden_vectors() {
    let url = signed_vehicle_get(
        "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?field=soc&field=door&field=soc&b=2&a=1&sign=stale&app_id=99999&region=us",
        "token-alpha-123",
        "device-alpha",
        1_700_000_000_123,
    )
    .unwrap();
    assert_eq!(
        url.as_str(),
        "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?field=soc&field=door&field=soc&b=2&a=1&app_id=10002&region=cn&app_ver=6.9.0&device_id=device-alpha&lang=zh-CN&timestamp=1700000000&sign=f4d7e1d1bf718777cc4bef590ccc0bfd"
    );
    assert_eq!(url.query_pairs().filter(|(k, _)| k == "field").count(), 3);

    let url = signed_vehicle_get(
        "https://icar.nio.com/api/2/rvs/vehicle/VIN123/status?q=hello%20world&city=%E4%B8%8A%E6%B5%B7&plus=a%2Bb&field=soc",
        "token-beta-456",
        "device-beta",
        1_712_345_678_999,
    )
    .unwrap();
    let sign = url
        .query_pairs()
        .find(|(k, _)| k == "sign")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(sign, "435b22f71dfae1c9e89807abfb15426d");
    assert!(url.as_str().contains("q=hello+world"));
    assert!(url.as_str().contains("city=%E4%B8%8A%E6%B5%B7"));
    assert!(url.as_str().contains("plus=a%2Bb"));
    assert_eq!(
        url.query_pairs().find(|(k, _)| k == "timestamp").unwrap().1,
        "1712345678"
    );
}

#[test]
fn signed_onvo_get_matches_golden_vector() {
    // The request of the ONVO Android app (2.11.1), with a made-up account, token and device, and
    // the app id of the web login that the token is from.
    let url = signed_onvo_get(
        "https://icar.onvo.cn/api/1/poseidon/switch/cars?account_id=100000001&subscribe_query=true",
        "token-onvo",
        "device-onvo",
        1_700_000_000_000,
    )
    .unwrap();
    let sign = url
        .query_pairs()
        .find(|(k, _)| k == "sign")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        sign,
        "6854f865a296e6b58d6588eeb1cd48a3f2c9b6a7bdf95e22468640e782fc83fb"
    );
    for (k, v) in [
        ("app_id", "101549"),
        ("app_ver", "2.11.1"),
        ("hash_type", "sha256"),
        ("lang", "zh-cn"),
        ("language", "zh-CN"),
        ("region", "cn"),
        ("timestamp", "1700000000"),
        ("account_id", "100000001"),
        ("subscribe_query", "true"),
        ("origin_app_id", "1100173"),
        ("token_app_id", "1100173"),
    ] {
        assert!(
            url.query_pairs().any(|(qk, qv)| qk == k && qv == v),
            "missing {k}={v}"
        );
    }
}

#[test]
fn signed_firefly_get_matches_golden_vector() {
    // Computed from the secret recovered from the Firefly Android app (2.11.0) memory;
    // the same formula was verified against a live request with the app's token.
    let url = signed_firefly_get(
        "https://icar.firefly.com.cn/api/1/poseidon/switch/cars?account_id=fy-account-1&subscribe_query=true",
        "token-fy",
        "device-fy",
        1_700_000_000_000,
    )
    .unwrap();
    let sign = url
        .query_pairs()
        .find(|(k, _)| k == "sign")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        sign,
        "9cce2e6205eea13dc06c8c4456527ab8e232a8939adc3bf2cc5cb363cb1776c6"
    );
    for (k, v) in [
        ("app_id", "101987"),
        ("app_ver", "2.11.0"),
        ("app_channel", "tencent"),
        ("hash_type", "sha256"),
        ("lang", "zh-cn"),
        ("language", "zh-CN"),
        ("region", "cn"),
        ("timestamp", "1700000000"),
        ("account_id", "fy-account-1"),
        ("subscribe_query", "true"),
        ("origin_app_id", "1100512"),
        ("token_app_id", "1100512"),
    ] {
        assert!(
            url.query_pairs().any(|(qk, qv)| qk == k && qv == v),
            "missing {k}={v}"
        );
    }
}

#[test]
fn vehicle_and_widget_urls_keep_expected_params() {
    let status = vehicle_url("car-1").unwrap();
    assert_eq!(
        status.origin().ascii_serialization().as_str(),
        "https://icar.nio.com"
    );
    assert_eq!(status.path(), "/api/2/rvs/vehicle/car-1/status");
    assert_eq!(
        status.query_pairs().filter(|(k, _)| k == "field").count(),
        17
    );
    assert!(status
        .query_pairs()
        .any(|(k, v)| k == "field" && v == "soc"));
    // Without the app the login was made for, NIO refuses the status pack and the car falls
    // back to the widget, which carries no tyre readings.
    assert!(status
        .query_pairs()
        .any(|(k, v)| k == "origin_app_id" && v == "1100518"));
    assert!(status
        .query_pairs()
        .any(|(k, v)| k == "token_app_id" && v == "1100518"));

    let widget = widget_url("car-1").unwrap();
    assert_eq!(
        widget.origin().ascii_serialization().as_str(),
        "https://app.nio.com"
    );
    assert_eq!(widget.path(), "/app/api/icar/v2/widget/info");
    assert_eq!(
        widget
            .query_pairs()
            .find(|(k, _)| k == "vehicle_id")
            .unwrap()
            .1,
        "car-1"
    );
    assert_eq!(
        widget
            .query_pairs()
            .find(|(k, _)| k == "widget_size")
            .unwrap()
            .1,
        "large"
    );
}

#[test]
fn signed_status_keeps_and_signs_the_origin_app_id() {
    let base = vehicle_url("car-1").unwrap();
    let url = signed_vehicle_get(
        base.as_str(),
        "token-alpha-123",
        "device-alpha",
        1_700_000_000_123,
    )
    .unwrap();
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert!(pairs
        .iter()
        .any(|(k, v)| k == "origin_app_id" && v == "1100518"));
    assert!(pairs
        .iter()
        .any(|(k, v)| k == "token_app_id" && v == "1100518"));
    // The signature covers them: dropping them from the material must change the sign.
    let mut sorted = pairs
        .iter()
        .filter(|(k, _)| k != "sign")
        .cloned()
        .collect::<Vec<_>>();
    sorted.sort_by(|(ka, va), (kb, vb)| {
        ka.encode_utf16()
            .cmp(kb.encode_utf16())
            .then_with(|| va.encode_utf16().cmp(vb.encode_utf16()))
    });
    let canonical = sorted
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let material = format!(
        "GET/api/2/rvs/vehicle/car-1/status?{canonical}2bc9b00fdcf8f7ded6d77afdd7077e79Bearer token-alpha-123"
    );
    let expected = md5_hex(&material);
    let actual = pairs.iter().find(|(k, _)| k == "sign").unwrap().1.clone();
    assert_eq!(actual, expected);
    // The same query without the origin app params signs differently.
    let stripped = sorted
        .iter()
        .filter(|(k, _)| k != "origin_app_id" && k != "token_app_id")
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let without = md5_hex(&format!(
        "GET/api/2/rvs/vehicle/car-1/status?{stripped}2bc9b00fdcf8f7ded6d77afdd7077e79Bearer token-alpha-123"
    ));
    assert_ne!(actual, without);
}

#[test]
fn widget_sign_matches_all_algorithms() {
    let params = WidgetParams {
        region: "cn".into(),
        app_id: "10002".into(),
        timestamp: "1700000000".into(),
        lang: "zh-CN".into(),
        vehicle_id: "VIN123".into(),
        app_ver: "6.5.3".into(),
        device_id: "device-abc".into(),
        widget_functions: "rvs_set_doorlock,rvs_exe_findme".into(),
        widget_size: "medium".into(),
        sign: Some("should-not-be-signed".into()),
    };
    let secret = "widget-secret";
    assert_eq!(
        compute_widget_sign(&params, secret, WidgetAlgo::Md5Append),
        "6c28a684ae510118126bf17127557208"
    );
    assert_eq!(
        compute_widget_sign(&params, secret, WidgetAlgo::Md5Prepend),
        "a4a5c47b603976ba6627be85050c454f"
    );
    assert_eq!(
        compute_widget_sign(&params, secret, WidgetAlgo::Md5AppendKey),
        "d5f7643d3d5ce107c0867173b8668298"
    );
    assert_eq!(
        compute_widget_sign(&params, secret, WidgetAlgo::parse("unknown")),
        "6c28a684ae510118126bf17127557208"
    );
}

#[test]
fn whitelist_only_allows_known_vehicle_and_gateway_routes() {
    let allow = |input: &str, method: &str| allowed_route(&Url::parse(input).unwrap(), method);
    assert_eq!(
        allow("https://app.nio.com/app/api/icar/v2/widget/info", "GET"),
        Some(RouteKind::Vehicle)
    );
    assert_eq!(
        allow("https://app.nio.com/app/api/icar/v2/switch/cars", "GET"),
        Some(RouteKind::Vehicle)
    );
    assert_eq!(
        allow("https://icar.nio.com/api/2/rvs/vehicle/car-1/status", "GET"),
        Some(RouteKind::Vehicle)
    );
    assert_eq!(
        allow(
            "https://icar.nio.com/api/1/vehicle/journeys/daily_data",
            "GET"
        ),
        Some(RouteKind::Vehicle)
    );
    assert_eq!(
        allow(
            "https://gateway-front-external.nio.com/moat/10086/c/award_cn/checkin",
            "POST"
        ),
        Some(RouteKind::Gateway)
    );
    assert_eq!(
        allow(
            "https://gateway-front-external.nio.com/moat/10086//c/award_cn/checkin",
            "POST"
        ),
        Some(RouteKind::Gateway)
    );
    assert_eq!(
        allow(
            "https://gateway-front-external.nio.com/moat/10086/n/c/award/square",
            "GET"
        ),
        Some(RouteKind::Gateway)
    );
    assert_eq!(
        allow(
            "https://gateway-front-external.nio.com/moat/10086/c/award_cn/reparation",
            "GET"
        ),
        None
    );
    assert_eq!(
        allow(
            "https://gateway-front-external.nio.com/moat/10086/unknown",
            "GET"
        ),
        None
    );
    assert_eq!(
        allow("https://app.nio.com/app/api/icar/v2/unknown", "GET"),
        None
    );
    assert_eq!(
        allow("https://app.nio.com/app/api/icar/v2/widget/info", "POST"),
        None
    );
    assert_eq!(
        allow("https://icar.nio.com/api/2/rvs/vehicle/car-1/other", "GET"),
        None
    );
    assert_eq!(allow("https://example.org/status", "GET"), None);
    assert_eq!(
        allow(
            "https://user:pass@gateway-front-external.nio.com/moat/10086/c/award_cn/checkin",
            "POST"
        ),
        None
    );
}

#[test]
fn error_classification_matches_ts_contract() {
    let sign = classify_vehicle_api_failure(Some(&json!({"result_code": "sign_failed"})), 403);
    assert_eq!(sign.kind, NioErrorKind::Sign);
    let auth = classify_vehicle_api_failure(
        Some(&json!({"result_code": "token_invalid", "display_msg": "请重新登录"})),
        400,
    );
    assert_eq!(auth.kind, NioErrorKind::Auth);
    assert_eq!(
        classify_vehicle_api_failure(None, 401).kind,
        NioErrorKind::Auth
    );
    assert_eq!(
        classify_vehicle_api_failure(
            Some(&json!({"result_code": "ok", "message": "bad token"})),
            500
        )
        .kind,
        NioErrorKind::Auth
    );
    let generic = classify_vehicle_api_failure(
        Some(&json!({"result_code": "biz_error", "display_msg": "车辆服务繁忙"})),
        500,
    );
    assert_eq!(generic.kind, NioErrorKind::Generic);
    assert_eq!(generic.message, "车辆 API 失败: 车辆服务繁忙");

    let change_success = classify_change_api_failure(Some(&json!({"resultCode": "0000"})), 200);
    assert_eq!(change_success.kind, NioErrorKind::Generic);
    assert!(change_success.message.contains("换电接口不应在此分类"));
    assert_eq!(
        classify_change_api_failure(
            Some(&json!({"resultCode": "0002", "resultMsg": "用户名不能为空"})),
            200
        )
        .kind,
        NioErrorKind::Auth
    );
    assert_eq!(
        classify_change_api_failure(None, 403).kind,
        NioErrorKind::Auth
    );
    let change_generic = classify_change_api_failure(
        Some(&json!({"resultCode": "E1", "resultMsg": "系统繁忙"})),
        502,
    );
    assert_eq!(change_generic.kind, NioErrorKind::Generic);

    assert_eq!(error_kind_label(Some(NioErrorKind::Sign)), "签名错误");
    assert_eq!(error_kind_label(Some(NioErrorKind::Auth)), "Token 错误");
    assert_eq!(error_kind_label(None), "拉取错误");
    assert!(error_kind_hint(Some(NioErrorKind::Sign))
        .unwrap()
        .contains("更新 Token"));
    assert!(error_kind_hint(Some(NioErrorKind::Auth))
        .unwrap()
        .contains("重新登录"));
    assert_eq!(error_kind_hint(Some(NioErrorKind::Generic)), None);
}

#[test]
fn session_response_classification_matches_ts() {
    let sign = classify_session_response(
        true,
        false,
        403,
        Some(&json!({"result_code": "sign_failed"})),
    )
    .unwrap();
    assert_eq!(sign.kind, NioErrorKind::Sign);
    let auth = classify_session_response(
        true,
        false,
        401,
        Some(&json!({"result_code": "token_expired"})),
    )
    .unwrap();
    assert_eq!(auth.kind, NioErrorKind::Auth);
    let access = classify_session_response(
        true,
        false,
        200,
        Some(&json!({"result_code": "unauthorized"})),
    )
    .unwrap();
    assert_eq!(access.kind, NioErrorKind::Generic);
    assert!(access.message.contains("实时车况未获授权"));
    let widget = classify_session_response(false, true, 403, Some(&json!({}))).unwrap();
    assert!(widget.message.contains("小组件车况未获授权"));
    assert!(
        classify_session_response(true, false, 200, Some(&json!({"result_code": "success"})))
            .is_none()
    );
}

#[test]
fn header_helpers_reject_non_latin1_and_normalize_bearer() {
    assert_eq!(
        assert_ascii_header_value("Authorization", "Bearer abc").unwrap(),
        "Bearer abc"
    );
    assert!(assert_ascii_header_value("Authorization", "Bearer 中文").is_err());
    let mut headers = BTreeMap::new();
    headers.insert("X-Empty".to_string(), String::new());
    headers.insert("Accept".to_string(), "*/*".to_string());
    let cleaned = sanitize_headers(&headers).unwrap();
    assert_eq!(cleaned.len(), 1);
    assert_eq!(
        normalize_bearer_token(Some("  abc  "), "field")
            .unwrap()
            .as_deref(),
        Some("Bearer abc")
    );
    assert_eq!(
        normalize_bearer_token(Some("Bearer abc"), "field")
            .unwrap()
            .as_deref(),
        Some("Bearer abc")
    );
    assert_eq!(normalize_bearer_token(Some("   "), "field").unwrap(), None);
}

#[test]
fn discover_vehicles_parses_list_and_deduplicates() {
    let body = json!({
        "result_code": "success",
        "data": {"cars": [
            {"display_name": "ES6", "image": "https://cdn-app.nio.com/a.png?update_time=1", "vehicle_profile": {"vehicle_id": "car-one", "model_type": "ES6"}},
            {"model_type": "ET5", "vehicle_id": "car-two", "image": "https://nio.com.example.org/a.png"},
            {"display_name": "dup", "vehicle_id": "car-one"},
            {"display_name": "bad id", "vehicle_id": "bad id!"}
        ]}
    });
    let cars = discover_vehicles_from_payload(&body, true, 200).unwrap();
    assert_eq!(cars.len(), 2);
    assert_eq!(cars[0].id, "car-one");
    assert_eq!(cars[0].name, "ES6");
    assert_eq!(cars[0].model.as_deref(), Some("ES6"));
    assert_eq!(
        cars[0].image.as_deref(),
        Some("https://cdn-app.nio.com/a.png?update_time=1")
    );
    assert_eq!(cars[1].id, "car-two");
    assert_eq!(cars[1].image, None, "only NIO's servers");
    assert_eq!(cars[1].name, "ET5");
    let err = discover_vehicles_from_payload(&json!({"result_code": "sign_failed"}), true, 200)
        .unwrap_err();
    assert_eq!(err.kind, NioErrorKind::Sign);
}

/// The fields of a form are signed but stay in the body. Firefly refuses a signature without them
/// (`sign_failed`); with them it accepted a real check-in on 2027-01-01.
#[test]
fn signed_firefly_covers_the_form_but_keeps_it_out_of_the_address() {
    let form = Some("event=checkin&empty=");
    let sign = |method: &str, form: Option<&str>| {
        let now = 1_700_000_000_000;
        signed_firefly(
            method,
            FIREFLY_CHECKIN_URL,
            form,
            "token-fy",
            "device-fy",
            now,
        )
        .unwrap()
    };
    let url = sign("POST", form);
    let value = |name: &str| url.query_pairs().find(|(k, _)| k == name);
    assert!(
        value("event").is_none() && value("empty").is_none(),
        "{url}"
    );
    assert_eq!(
        value("sign").unwrap().1,
        "2eee7d467270f265570afe54b2b05b4e86dfdd1aa85aa45f5892a456f5bd7029"
    );
    assert_ne!(sign("POST", None), url);
    assert_ne!(sign("GET", form), url);
}
