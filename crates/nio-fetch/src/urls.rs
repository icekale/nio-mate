use md5::{Digest, Md5};
use nio_auth::Brand;
use sha2::Sha256;
use url::Url;

/** The app the login was made for; the status pack is refused without it. */
pub const LOGIN_APP_ID: &str = "1100518";
pub const APP_VERSION: &str = "6.9.0";
pub const SIGN_SECRET_SUFFIX: &str = "2bc9b00fdcf8f7ded6d77afdd7077e79";

/** ONVO (乐道) app: separate app id, SHA-256 signing and its own secret. */
pub const ONVO_APP_ID: &str = "101549";
pub const ONVO_APP_VERSION: &str = "2.11.1";
pub const ONVO_SIGN_SECRET: &str = "f7C1a44ebddd2bf6f26Ec5cdfd40ca4e";
/// The app id the web login issues tokens for; vehicle calls must name it.
pub const ONVO_LOGIN_APP_ID: &str = "1100173";
pub const ONVO_USER_AGENT: &str =
    "NioApp/2.11.1 Dalvik/2.1.0 (Linux; U; Android 16; PJD110 Build/BP2A.250605.015)";
/// Read-only fields ONVO's app asks for, known to be answered (#181).
pub const ONVO_VEHICLE_FIELDS: [&str; 8] = [
    "offcar_mode_status",
    "special",
    "connection",
    "exterior",
    "position",
    "soc",
    "hvac",
    "door",
];
/// The rest of the 24 fields ONVO's own app (2.11.1, `StatusField`) asks for on every poll, so the
/// tyres, windows, heating, low-voltage battery and more come back too. Not yet confirmed with an
/// ONVO car.
pub const ONVO_EXTRA_FIELDS: [&str; 16] = [
    "light",
    "window",
    "fota",
    "maintain",
    "heating",
    "mix_auth",
    "tyre",
    "remote_operate_status",
    "frdg",
    "nearby_car_ctrl",
    "key",
    "trip_share_status",
    "offcar_power_swap_status",
    "power_swap_order",
    "charge_status_order",
    "lv_batt",
];

/** Firefly (萤火虫) app: its own app id, SHA-256 signing and secret. */
pub const FIREFLY_APP_ID: &str = "101987";
pub const FIREFLY_APP_VERSION: &str = "2.11.0";
pub const FIREFLY_USER_AGENT: &str =
    "Dalvik/2.1.0 (Linux; U; Android 16; PJD110 Build/BP2A.250605.015)/2.11.0-Lifestyle-Android";
pub const FIREFLY_SIGN_SECRET: Option<&str> = Some("6306b657e9144b33c3b5b809d985a3c6");
/// The app id the web login issues tokens for; vehicle calls must name it.
pub const FIREFLY_LOGIN_APP_ID: &str = "1100512";
/// The status sections the Firefly app asks for (26, from a public capture).
pub const FIREFLY_VEHICLE_FIELDS: [&str; 26] = [
    "offcar_mode_status",
    "special",
    "connection",
    "exterior",
    "position",
    "soc",
    "hvac",
    "door",
    "window",
    "light",
    "tyre",
    "fota",
    "heating",
    "maintain",
    "lv_batt",
    "frdg",
    "remote_operate_status",
    "key",
    "mix_auth",
    "device_status",
    "mode",
    "power_swap_order",
    "trip_share_status",
    "charge_status_order",
    "offcar_power_swap_status",
    "nearby_car_ctrl",
];
pub const VEHICLE_FIELDS: [&str; 17] = [
    "offcar_mode_status",
    "special",
    "connection",
    "exterior",
    "position",
    "soc",
    "hvac",
    "ac_status",
    "door",
    "window",
    "light_status",
    "tyre",
    "fota",
    // Sections the widget used to supply; the status pack leaves them out unless asked.
    "heating",
    "maintain",
    "lv_batt",
    "frdg",
];

pub fn md5_hex(input: &str) -> String {
    let digest = Md5::digest(input.as_bytes());
    let mut out = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub fn vehicle_url(vehicle_id: &str) -> Result<Url, url::ParseError> {
    let encoded: String = url::form_urlencoded::byte_serialize(vehicle_id.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let mut url = Url::parse(&format!(
        "https://icar.nio.com/api/2/rvs/vehicle/{encoded}/status"
    ))?;
    {
        let mut query = url.query_pairs_mut();
        for field in VEHICLE_FIELDS {
            query.append_pair("field", field);
        }
        // NIO answers `origin_app_id mismatch` unless the request names the app the login
        // came from, and falls back to the widget, which has no tyre readings.
        query.append_pair("origin_app_id", LOGIN_APP_ID);
        query.append_pair("token_app_id", LOGIN_APP_ID);
    }
    Ok(url)
}

/// The app id under which the web login of each brand is made; most services want to be told.
pub fn login_app_id(brand: Brand) -> &'static str {
    match brand {
        Brand::Nio => LOGIN_APP_ID,
        Brand::Onvo => ONVO_LOGIN_APP_ID,
        Brand::Firefly => FIREFLY_LOGIN_APP_ID,
    }
}

/// The warnings the car shows right now, such as a flat tyre; empty when all is well.
pub fn vehicle_warnings_url(brand: Brand, vehicle_id: &str) -> Result<Url, url::ParseError> {
    let origin = match brand {
        Brand::Nio => "https://icar.nio.com",
        Brand::Onvo => "https://icar.onvo.cn",
        Brand::Firefly => "https://icar.firefly.com.cn",
    };
    let mut url = Url::parse(&format!("{origin}/api/1/vehicle/"))?;
    if let Ok(mut path) = url.path_segments_mut() {
        path.pop_if_empty().extend([vehicle_id, "alarm_for_app"]);
    }
    let app_id = login_app_id(brand);
    url.query_pairs_mut()
        .append_pair("field", "wti_alarm")
        .append_pair("origin_app_id", app_id)
        .append_pair("token_app_id", app_id);
    Ok(url)
}

/// The page of one swap order, which the app of each brand asks its own gateway for.
pub fn swap_order_url(brand: Brand, order: &str) -> String {
    let origin = match brand {
        Brand::Nio => "https://app.nio.com",
        Brand::Onvo => "https://app-alps.nio.com",
        Brand::Firefly => "https://app.firefly.com.cn",
    };
    format!("{origin}/app/api/pe/v1/swap/order/{order}")
}

/// The batteries a swap station holds for one car, and who is waiting there. Only NIO's gateway has
/// this address; it takes the signatures of the other brands as well.
pub fn station_batteries_url(station: &str, vehicle_id: &str) -> Result<Url, url::ParseError> {
    let mut url = Url::parse("https://app.nio.com/app/api/pe/v2/power/swap/battery-list")?;
    url.query_pairs_mut()
        .append_pair("parking_lot_id", station)
        .append_pair("swap_id", station)
        .append_pair("vehicle_id", vehicle_id);
    Ok(url)
}

pub fn widget_url(vehicle_id: &str) -> Result<Url, url::ParseError> {
    let mut url = Url::parse("https://app.nio.com/app/api/icar/v2/widget/info")?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("vehicle_id", vehicle_id);
        query.append_pair("widget_size", "large");
        query.append_pair(
            "widget_functions",
            "rvs_set_doorlock,rvs_set_air_conditioner,rvs_set_tailgate,rvs_exe_findme",
        );
    }
    Ok(url)
}

/// ONVO car list: the account id is required, and the app always asks to subscribe.
pub fn onvo_car_list_url(account_id: &str) -> Result<Url, url::ParseError> {
    car_list_url("https://icar.onvo.cn", account_id)
}

/// Firefly's check-in, on the page 「我的」 of its app: GET tells whether today is done, POST with the
/// form `event=checkin` checks in.
pub const FIREFLY_CHECKIN_URL: &str = "https://app.firefly.com.cn/n/c/user/award/checkin";

/// The search of Firefly's community, for its articles and the goods of its shop.
pub const FIREFLY_SEARCH_URL: &str = "https://app.firefly.com.cn/n/c/csd/search/augment/tabular";

/// Firefly car list, confirmed from the Android app's route table.
pub fn firefly_car_list_url(account_id: &str) -> Result<Url, url::ParseError> {
    car_list_url("https://icar.firefly.com.cn", account_id)
}

fn car_list_url(origin: &str, account_id: &str) -> Result<Url, url::ParseError> {
    let mut url = Url::parse(&format!("{origin}/api/1/poseidon/switch/cars"))?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("account_id", account_id);
        query.append_pair("subscribe_query", "true");
    }
    Ok(url)
}

/// `extras` asks for the tyres and windows as well.
pub fn onvo_vehicle_url(vehicle_id: &str, extras: bool) -> Result<Url, url::ParseError> {
    let mut fields = ONVO_VEHICLE_FIELDS.to_vec();
    if extras {
        fields.extend(ONVO_EXTRA_FIELDS);
    }
    status_url("https://icar.onvo.cn", vehicle_id, &fields)
}

pub fn firefly_vehicle_url(vehicle_id: &str) -> Result<Url, url::ParseError> {
    status_url(
        "https://icar.firefly.com.cn",
        vehicle_id,
        &FIREFLY_VEHICLE_FIELDS,
    )
}

fn status_url(origin: &str, vehicle_id: &str, fields: &[&str]) -> Result<Url, url::ParseError> {
    let encoded: String = url::form_urlencoded::byte_serialize(vehicle_id.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let mut url = Url::parse(&format!("{origin}/api/2/rvs/vehicle/{encoded}/status"))?;
    {
        let mut query = url.query_pairs_mut();
        for field in fields {
            query.append_pair("field", field);
        }
    }
    Ok(url)
}

fn js_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn set_param(pairs: &mut Vec<(String, String)>, key: &str, value: &str) {
    let mut found = false;
    let mut i = 0;
    while i < pairs.len() {
        if pairs[i].0 == key {
            if !found {
                pairs[i].1 = value.to_string();
                found = true;
                i += 1;
            } else {
                pairs.remove(i);
            }
        } else {
            i += 1;
        }
    }
    if !found {
        pairs.push((key.to_string(), value.to_string()));
    }
}

/// NIO vehicle status GET signing: sorted decoded query + constants + secret + bearer.
pub fn signed_vehicle_get(
    input: &str,
    token: &str,
    device_id: &str,
    now_ms: i64,
) -> Result<Url, String> {
    signed_get(input, &format!("Bearer {token}"), device_id, now_ms)
}

/// The same signature for a request without a login.
pub fn signed_public_get(input: &str, now_ms: i64) -> Result<Url, String> {
    signed_get(input, "", "nio-mate", now_ms)
}

/// ONVO (乐道) GET signing: same shape as NIO, but SHA-256, its own app id and secret.
pub fn signed_onvo_get(
    input: &str,
    token: &str,
    device_id: &str,
    now_ms: i64,
) -> Result<Url, String> {
    let params = [
        ("app_id", ONVO_APP_ID),
        ("app_ver", ONVO_APP_VERSION),
        ("device_id", device_id),
        ("region", "cn"),
        ("language", "zh-CN"),
        ("lang", "zh-cn"),
        ("hash_type", "sha256"),
        ("app_channel", "tencent"),
        // Without both the answer is `origin_app_id mismatch`, as with Firefly below; an owner
        // of an L80 found out (#181).
        ("origin_app_id", ONVO_LOGIN_APP_ID),
        ("token_app_id", ONVO_LOGIN_APP_ID),
    ];
    signed_sha256("GET", input, None, token, &params, ONVO_SIGN_SECRET, now_ms)
}

/// Firefly (萤火虫) GET signing, confirmed from the Android app and a live request.
pub fn signed_firefly_get(
    input: &str,
    token: &str,
    device_id: &str,
    now_ms: i64,
) -> Result<Url, String> {
    signed_firefly("GET", input, None, token, device_id, now_ms)
}

/// The same for any method. The fields of a form are signed along with the query.
pub fn signed_firefly(
    method: &str,
    input: &str,
    form: Option<&str>,
    token: &str,
    device_id: &str,
    now_ms: i64,
) -> Result<Url, String> {
    let secret = FIREFLY_SIGN_SECRET.ok_or("萤火虫车辆接口的签名密钥尚未取得，暂时读不到车辆")?;
    let params = [
        ("app_id", FIREFLY_APP_ID),
        ("app_ver", FIREFLY_APP_VERSION),
        ("device_id", device_id),
        ("app_channel", "tencent"),
        ("region", "cn"),
        ("language", "zh-CN"),
        ("lang", "zh-cn"),
        ("hash_type", "sha256"),
        // The vehicle API checks the token belongs to this app id. Web login issues
        // tokens for 1100512 while signing uses the Android app id; verified 2026-12-30.
        ("origin_app_id", FIREFLY_LOGIN_APP_ID),
        ("token_app_id", FIREFLY_LOGIN_APP_ID),
    ];
    signed_sha256(method, input, form, token, &params, secret, now_ms)
}

fn signed_sha256(
    method: &str,
    input: &str,
    form: Option<&str>,
    token: &str,
    params: &[(&str, &str)],
    secret: &str,
    now_ms: i64,
) -> Result<Url, String> {
    let authorization = format!("Bearer {token}");
    let mut url = Url::parse(input).map_err(|e| e.to_string())?;
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.retain(|(k, _)| k != "sign");
    for (key, value) in params {
        set_param(&mut pairs, key, value);
    }
    set_param(&mut pairs, "timestamp", &(now_ms / 1000).to_string());

    let mut sorted = pairs.clone();
    let fields = url::form_urlencoded::parse(form.unwrap_or_default().as_bytes());
    sorted.extend(fields.into_owned().filter(|(_, value)| !value.is_empty()));
    sorted.sort_by(|(ka, va), (kb, vb)| js_cmp(ka, kb).then_with(|| js_cmp(va, vb)));
    let canonical = sorted
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let material = format!("{method}{}?{canonical}{secret}{authorization}", url.path());
    set_param(&mut pairs, "sign", &sha256_hex(&material));

    url.set_query(None);
    {
        let mut query = url.query_pairs_mut();
        for (k, v) in &pairs {
            query.append_pair(k, v);
        }
    }
    Ok(url)
}

fn signed_get(
    input: &str,
    authorization: &str,
    device_id: &str,
    now_ms: i64,
) -> Result<Url, String> {
    let mut url = Url::parse(input).map_err(|e| e.to_string())?;
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.retain(|(k, _)| k != "sign");
    set_param(&mut pairs, "app_id", "10002");
    set_param(&mut pairs, "app_ver", APP_VERSION);
    set_param(&mut pairs, "device_id", device_id);
    set_param(&mut pairs, "region", "cn");
    set_param(&mut pairs, "lang", "zh-CN");
    set_param(&mut pairs, "timestamp", &(now_ms / 1000).to_string());

    let mut sorted = pairs.clone();
    sorted.sort_by(|(ka, va), (kb, vb)| js_cmp(ka, kb).then_with(|| js_cmp(va, vb)));
    let canonical = sorted
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let material = format!(
        "GET{}?{canonical}{SIGN_SECRET_SUFFIX}{authorization}",
        url.path()
    );
    let sign = md5_hex(&material);
    set_param(&mut pairs, "sign", &sign);

    url.set_query(None);
    {
        let mut query = url.query_pairs_mut();
        for (k, v) in &pairs {
            query.append_pair(k, v);
        }
    }
    Ok(url)
}
