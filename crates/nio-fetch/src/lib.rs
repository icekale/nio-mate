pub mod client;
pub mod errors;
pub mod headers;
pub mod poll;
pub mod unreached;
pub mod urls;
pub mod vehicle;
pub mod vehicles;
pub mod whitelist;
pub mod widget;

pub use client::{HttpRequest, HttpResponse, Renewer, ReqwestTransport, SessionClient, Transport};
pub use errors::{
    classify_change_api_failure, classify_session_response, classify_vehicle_api_failure,
    error_kind_hint, error_kind_label, NioError, NioErrorKind,
};
pub use headers::{assert_ascii_header_value, normalize_bearer_token, sanitize_headers};
pub use poll::{
    change_poll_interval_sec, is_daytime, min_vehicle_poll_sec, parse_poll_sec, remaining_poll_sec,
    vehicle_poll_info, vehicle_poll_reason, VehiclePollInfo,
};
pub use unreached::{is_unreached, reached, unreached};
pub use urls::{
    firefly_car_list_url, firefly_vehicle_url, login_app_id, md5_hex, onvo_car_list_url,
    onvo_vehicle_url, sha256_hex, signed_firefly, signed_firefly_get, signed_onvo_get,
    signed_public_get, signed_vehicle_get, station_batteries_url, swap_order_url, vehicle_url,
    vehicle_warnings_url, widget_url, APP_VERSION, FIREFLY_APP_ID, FIREFLY_APP_VERSION,
    FIREFLY_CHECKIN_URL, FIREFLY_LOGIN_APP_ID, FIREFLY_SEARCH_URL, FIREFLY_SIGN_SECRET,
    FIREFLY_USER_AGENT, LOGIN_APP_ID, ONVO_APP_ID, ONVO_APP_VERSION, ONVO_SIGN_SECRET,
    ONVO_USER_AGENT,
};
pub const CAR_LIST_URL: &str = "https://app.nio.com/app/api/icar/v2/switch/cars";
pub use vehicle::{
    append_snapshot_history, gcj02_to_wgs84, is_upgrading, map_coords_from_gcj02,
    map_coords_to_gcj02, matches_vehicle, normalize_rvs_payload, snapshot_from_payload,
    snapshot_history_key, VehicleSnapshot, HISTORY_MAX_POINTS,
};
pub use vehicles::{discover_vehicles_from_payload, ordered_vehicles_from_payload};
pub use whitelist::{allowed_route, gateway_route_methods, RouteKind, GATEWAY_ORIGIN};
pub use widget::{compute_widget_sign, widget_canonical_query, WidgetAlgo, WidgetParams};
