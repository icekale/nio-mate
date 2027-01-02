use url::Url;

pub const GATEWAY_ORIGIN: &str = "https://gateway-front-external.nio.com";

pub fn gateway_route_methods(path: &str) -> Option<&'static [&'static str]> {
    const GET: &[&str] = &["GET"];
    const GET_POST: &[&str] = &["GET", "POST"];
    const POST: &[&str] = &["POST"];
    const PUT: &[&str] = &["PUT"];
    Some(match path {
        "/moat/10086/n/c/award/square"
        | "/moat/10086/n/c/award/v2/square"
        | "/moat/10086/n/c/award/task/home"
        | "/moat/10086/n/c/user/checkin/info"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/in_progress"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/completed/page"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/failed/page"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/finished"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/page"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/detail"
        | "/moat/10086/n/c/csd-config/config"
        | "/moat/10086/n/a/csd-activity/collection/my_detail"
        | "/moat/10086/n/a/csd-activity/collection/participation/detail"
        | "/moat/10086/n/a/csd-activity/collection/detail"
        | "/moat/10086/n/a/csd/reward/config"
        | "/moat/10086/n/a/csd_community/h5/community/joined"
        | "/moat/10086/c/task_cn/home"
        | "/moat/2001244/n/a/csd-activity/collection/list"
        // The check-in page with the card of each day.
        | "/moat/2001244/n/c/csd-config/config"
        | "/moat/2001244/n/c/award/v2/square"
        | "/moat/2001244/n/a/app/interact/lottery/plan_info"
        | "/moat/2001244/n/a/app/interact/lottery/mystery_box/record_list"
        | "/moat/2001244/app/api/mercury/v1/landing-page/boxes"
        | "/moat/2001244/app/bs/mix/in/user/homepage/posts"
        | "/moat/1100461/api/1/vehicle/tele/achievement"
        | "/moat/1100461/api/1/vehicle/tele/achievement/detail"
        | "/moat/1100461/api/2/rvs/vehicle/smart_driving_mileage/query_statistic"
        | "/moat/1100461/api/2/rvs/vehicle/smart_driving_mileage/query_last_range"
        // The benefits of a car as 「我的权益」 lists them. The same service also hands them on to others.
        | "/moat/2001257/n/a/equity/center/getCardEquityList"
        // ONVO's benefit tasks and its scratch card of the day.
        | "/onvo/moat/2001251/n/a/csd-task/v2/in_progress/page"
        | "/onvo/moat/2001251/n/a/csd-task/v2/finished/page"
        | "/onvo/moat/2001251/n/a/gameplay/v1/moc/arrange/detail"
        // Firefly's season. Joining it and its prizes are not in this list.
        | "/firefly/moat/2001347/n/a/gameplay/lumin-season/task_center" => GET,
        // Only reads the tasks of the season, although it is a PUT.
        "/firefly/moat/2001347/n/a/gameplay/visitor/v1/brick/task/list/schedule" => PUT,
        "/moat/10086/c/award_cn/checkin" => GET_POST,
        "/moat/10086/n/a/gameplay/v1/moc/checkin_activity/reward/pending" => GET,
        "/moat/10086/c/award_cn/reparation"
        | "/moat/10086/c/task_cn/award/receive"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/award/receive"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/task/draw"
        | "/moat/10086/n/a/app/bs/csd-task/in/v2/welfare/task/schedule"
        | "/moat/10086/n/c/award/v2/checkin"
        | "/moat/10086/n/a/csd-page/recommendation/detail/area"
        | "/moat/10086/n/a/gameplay/v1/moc/checkin_activity/reward/ack"
        | "/moat/10086/n/c/app/event/sync"
        | "/moat/10086/n/a/csd-activity/checkin"
        | "/moat/2001244/n/a/gameplay/v1/moc/checkin_activity/card/claim"
        | "/moat/2001244/n/a/gameplay/v1/moc/checkin_activity/card/ack"
        | "/moat/2001244/n/a/app/interact/mystery_box/open"
        | "/moat/2001244/n/a/app/interact/mystery_box/receive"
        | "/moat/2001244/app/api/mercury/v1/landing-page/open-box"
        | "/moat/2001244/app/api/mercury/v1/landing-page/open-box/batch"
        | "/moat/2001248/v1/in/group-mystery-box/receive"
        // That an article or an item of the shop was looked at. The first one also takes likes.
        | "/firefly/moat/2001347/n/c/csd/counter"
        | "/firefly/moat/2001347/n/c/app/event/sync"
        | "/onvo/moat/2001251/n/a/csd-task/v2/award/receive"
        | "/onvo/moat/2001251/n/a/app/interact/mystery_box/open"
        | "/onvo/moat/2001251/n/a/app/interact/mystery_box/receive"
        | "/onvo/moat/2001251/n/a/gameplay/v1/moc/daily_onvo/mystery_box/expose"
        | "/moat/1100367/api/v1/otd/car/ext/general/serviceOrder/getTabOrder"
        // The same list for ONVO and Firefly. Next to it are addresses that remove orders.
        | "/moat/1100023/n/a/oip/serviceOrder/getTabOrder"
        | "/firefly/moat/2001399/n/a/oip/serviceOrder/getTabOrder"
        // Both only read. The same service also pays bills and signs up for automatic payment.
        | "/moat/2000158/v1/app/bill/list"
        | "/moat/2000158/v1/app/bill/detail"
        // Only reads the benefits of a car, although it is a POST.
        | "/moat/1100367/api/v1/otd/car/consumer/order/service/v3/init" => POST,
        _ => return None,
    })
}

fn collapse_slashes(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut last_slash = false;
    for ch in path.chars() {
        if ch == '/' {
            if !last_slash {
                out.push(ch);
            }
            last_slash = true;
        } else {
            out.push(ch);
            last_slash = false;
        }
    }
    out
}

/// One swap order. The same service also starts and pays swaps.
fn is_swap_order(path: &str) -> bool {
    let order = path.strip_prefix("/app/api/pe/v1/swap/order/");
    order.is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

fn is_vehicle_route(url: &Url) -> bool {
    let origin = url.origin().ascii_serialization();
    match origin.as_str() {
        "https://app.nio.com" => {
            let path = url.path();
            is_swap_order(path)
                || matches!(
                    path,
                    "/app/api/icar/v2/switch/cars"
                        | "/app/api/icar/v2/widget/info"
                        | "/app/api/pe/v2/power/swap/battery-list"
                )
        }
        "https://app-alps.nio.com" | "https://app.firefly.com.cn" => is_swap_order(url.path()),
        "https://icar.onvo.cn" | "https://icar.firefly.com.cn" => {
            let path = url.path();
            let car = |part: &str| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            };
            if path == "/api/1/poseidon/switch/cars" {
                true
            } else if let Some(car_id) = path
                .strip_prefix("/api/2/rvs/vehicle/")
                .and_then(|rest| rest.strip_suffix("/status"))
            {
                car(car_id)
            } else {
                path.strip_prefix("/api/1/vehicle/")
                    .and_then(|rest| rest.strip_suffix("/alarm_for_app"))
                    .is_some_and(car)
            }
        }
        "https://icar.nio.com" => {
            let path = url.path();
            if path.starts_with("/api/2/rvs/vehicle/") && path.ends_with("/status") {
                let middle = &path["/api/2/rvs/vehicle/".len()..path.len() - "/status".len()];
                !middle.is_empty()
                    && middle
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            } else if let Some(car) = path
                .strip_prefix("/api/1/vehicle/")
                .and_then(|rest| rest.strip_suffix("/alarm_for_app"))
            {
                !car.is_empty()
                    && car
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            } else {
                matches!(
                    path,
                    "/api/1/vehicle/journey_merge/status" | "/api/1/vehicle/journeys/daily_data"
                )
            }
        }
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    Vehicle,
    Gateway,
}

/// The trips and monthly reports of one car, as NIO's own web page reads them. Reading only:
/// the same service also deletes and merges trips.
fn is_trip_route(path: &str) -> bool {
    let id = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    // The trip pages of NIO, ONVO and Firefly; the gateway passes each on to the brand's `icar` host.
    let rest = path
        .strip_prefix("/moat/1100461/api/1/vehicle/")
        .or_else(|| path.strip_prefix("/onvo/moat/2000563/api/1/vehicle/"))
        .or_else(|| path.strip_prefix("/moat/2001390/api/1/vehicle/"));
    let Some(rest) = rest else {
        return false;
    };
    match rest.split('/').collect::<Vec<_>>()[..] {
        [car, "month_detail"] => id(car),
        [car, "journey_merge", trip] => id(car) && id(trip),
        _ => false,
    }
}

/// One workshop order and its fees, as the web pages of the three brands read them. Reading only: the
/// same service also changes, cancels and pays orders.
fn is_repair_route(path: &str) -> bool {
    let number = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && part.bytes().any(|b| b.is_ascii_digit())
    };
    let rest = path
        .strip_prefix("/moat/101684/v1/")
        .or_else(|| path.strip_prefix("/moat/1100420/v1/"))
        .or_else(|| path.strip_prefix("/moat/2000135/v1/"));
    let Some(rest) = rest else {
        return false;
    };
    match rest.split('/').collect::<Vec<_>>()[..] {
        ["orders", order] => number(order),
        ["repair", "maintenance-requirements-detail", order, "new"] => number(order),
        _ => false,
    }
}

/// Returns the route kind if the URL/method may receive the NIO bearer token.
pub fn allowed_route(url: &Url, method: &str) -> Option<RouteKind> {
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    if method == "GET" && is_vehicle_route(url) {
        return Some(RouteKind::Vehicle);
    }
    // Firefly's check-in: read with GET, done with POST. It is signed like the questions about a car.
    let mut address = url.clone();
    address.set_query(None);
    if matches!(method, "GET" | "POST") && address.as_str() == crate::FIREFLY_CHECKIN_URL {
        return Some(RouteKind::Vehicle);
    }
    if method == "GET" && address.as_str() == crate::FIREFLY_SEARCH_URL {
        return Some(RouteKind::Vehicle);
    }
    if url.origin().ascii_serialization() == GATEWAY_ORIGIN {
        let path = collapse_slashes(url.path());
        if method == "GET" && (is_trip_route(&path) || is_repair_route(&path)) {
            return Some(RouteKind::Gateway);
        }
        if let Some(methods) = gateway_route_methods(&path) {
            if methods.contains(&method) {
                return Some(RouteKind::Gateway);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trips_can_be_read_with_the_login_but_not_changed() {
        let route = |path: &str, method: &str| {
            let url = format!("{GATEWAY_ORIGIN}/moat/1100461/api/1/vehicle/{path}");
            allowed_route(&Url::parse(&url).unwrap(), method)
        };
        for path in [
            "car-1/month_detail?month=2026-11",
            "car-1/journey_merge/month_journeys?month=2026-11",
            "car-1/journey_merge/trip-1",
        ] {
            assert_eq!(route(path, "GET"), Some(RouteKind::Gateway), "{path}");
            assert_eq!(route(path, "POST"), None, "{path}");
        }
        for path in [
            "journey_merge/delete",
            "car-1/command/lock_doors",
            "car-1/journey_merge/trip-1/delete",
        ] {
            assert_eq!(route(path, "GET"), None, "{path}");
        }
        for path in [
            "1/vehicle/tele/achievement/detail",
            "2/rvs/vehicle/smart_driving_mileage/query_statistic",
        ] {
            let url = format!("{GATEWAY_ORIGIN}/moat/1100461/api/{path}?vehicle_id=car-1");
            let url = Url::parse(&url).unwrap();
            assert_eq!(allowed_route(&url, "GET"), Some(RouteKind::Gateway));
            assert_eq!(allowed_route(&url, "POST"), None);
        }
    }

    #[test]
    fn onvo_and_firefly_trips_can_be_read_but_not_changed() {
        for gateway in ["/onvo/moat/2000563", "/moat/2001390"] {
            let route = |path: &str, method: &str| {
                let url = format!("{GATEWAY_ORIGIN}{gateway}/api/1/vehicle/{path}");
                allowed_route(&Url::parse(&url).unwrap(), method)
            };
            for path in [
                "car-1/month_detail?month=2026-11",
                "car-1/journey_merge/month_journeys?month=2026-11",
                "car-1/journey_merge/trip-1",
            ] {
                assert_eq!(route(path, "GET"), Some(RouteKind::Gateway), "{path}");
                assert_eq!(route(path, "POST"), None, "{path}");
            }
            for path in [
                "journey_merge/delete",
                "car-1/journey_merge/trip-1/delete",
                "car-1/command/lock_doors",
            ] {
                assert_eq!(route(path, "GET"), None, "{path}");
            }
            for path in [
                "car-1/journey_merge/delete",
                "car-1/journey_merge/merge",
                "car-1/journey_merge/split",
                "car-1/journeys/set_switch",
            ] {
                assert_eq!(route(path, "POST"), None, "{path}");
            }
        }
    }

    #[test]
    fn warnings_and_station_batteries_can_only_be_read() {
        use nio_auth::Brand::{Firefly, Nio, Onvo};
        let warnings = |brand| crate::vehicle_warnings_url(brand, "car-1").unwrap();
        let batteries = crate::station_batteries_url("PS-NIO-1", "car-1").unwrap();
        for url in [
            warnings(Nio),
            warnings(Onvo),
            warnings(Firefly),
            batteries.clone(),
        ] {
            assert_eq!(
                allowed_route(&url, "GET"),
                Some(RouteKind::Vehicle),
                "{url}"
            );
            assert_eq!(allowed_route(&url, "POST"), None, "{url}");
        }
        // The gateways of the other brands answer 404 for the batteries.
        for host in ["app-alps.nio.com", "app.firefly.com.cn"] {
            let mut url = batteries.clone();
            url.set_host(Some(host)).unwrap();
            assert_eq!(allowed_route(&url, "GET"), None, "{host}");
        }
        for path in ["car-1/command/lock_doors", "a/b/alarm_for_app"] {
            let url = Url::parse(&format!("https://icar.nio.com/api/1/vehicle/{path}")).unwrap();
            assert_eq!(allowed_route(&url, "GET"), None, "{path}");
        }
    }

    #[test]
    fn check_in_cards_can_be_claimed_but_nothing_exchanged() {
        let route = |path: &str, method: &str| {
            let url = format!("{GATEWAY_ORIGIN}/moat/2001244/n/{path}");
            allowed_route(&Url::parse(&url).unwrap(), method)
        };
        assert!(route("c/award/v2/square?moc_id=1", "GET").is_some());
        for card in ["claim", "ack"] {
            let path = format!("a/gameplay/v1/moc/checkin_activity/card/{card}");
            assert!(route(&path, "POST").is_some(), "{card}");
        }
        let url = format!("{GATEWAY_ORIGIN}/moat/10086/n/a/award_cn/checkin/re-checkin");
        assert_eq!(allowed_route(&Url::parse(&url).unwrap(), "POST"), None);
        // A make-up check-in and the exchange use something up.
        for path in [
            "c/award/v2/re-checkin",
            "a/gameplay/v1/brick/prize/exchange",
        ] {
            assert_eq!(route(path, "POST"), None, "{path}");
        }
    }

    #[test]
    fn onvo_benefits_can_be_claimed_but_no_task_accepted() {
        let route = |path: &str, method: &str| {
            let url = format!("{GATEWAY_ORIGIN}/onvo/moat/2001251/n/a/csd-task/v2/{path}");
            allowed_route(&Url::parse(&url).unwrap(), method)
        };
        for list in ["in_progress/page", "finished/page"] {
            assert_eq!(route(list, "GET"), Some(RouteKind::Gateway), "{list}");
            assert_eq!(route(list, "POST"), None, "{list}");
        }
        assert_eq!(route("award/receive", "POST"), Some(RouteKind::Gateway));
        assert_eq!(route("award/receive", "GET"), None);
        assert_eq!(route("task/draw", "POST"), None);
    }

    #[test]
    fn the_firefly_check_in_is_the_only_award_address_that_gets_the_login() {
        let route = |url: &str, method: &str| allowed_route(&Url::parse(url).unwrap(), method);
        let own = crate::FIREFLY_CHECKIN_URL;
        for method in ["GET", "POST"] {
            assert_eq!(route(own, method), Some(RouteKind::Vehicle), "{method}");
            let signed = format!("{own}?app_id=101987");
            assert_eq!(route(&signed, method), Some(RouteKind::Vehicle), "{method}");
            for other in [
                format!("{own}/re-checkin"),
                own.replace("app.firefly.com.cn", "app.firefly.com.cn.example.com"),
                own.replace("https://", "http://"),
                own.replace("https://", "https://someone@"),
                "https://app.firefly.com.cn/n/c/user/award/list".into(),
            ] {
                assert_eq!(route(&other, method), None, "{method} {other}");
            }
        }
        assert_eq!(route(own, "DELETE"), None);
    }

    #[test]
    fn the_firefly_season_can_be_read_but_not_joined_or_spent() {
        let route = |path: &str, method: &str| {
            let url = format!("{GATEWAY_ORIGIN}/firefly/moat/2001347/n/{path}?hash_type=sha256");
            allowed_route(&Url::parse(&url).unwrap(), method)
        };
        for (path, method) in [
            ("a/gameplay/lumin-season/task_center", "GET"),
            ("a/gameplay/visitor/v1/brick/task/list/schedule", "PUT"),
            ("c/csd/counter", "POST"),
            ("c/app/event/sync", "POST"),
        ] {
            assert_eq!(route(path, method), Some(RouteKind::Gateway), "{path}");
            assert_eq!(route(path, "DELETE"), None, "{path}");
        }
        for path in [
            "a/gameplay/v1/brick/sign_up/create",
            "a/gameplay/v1/brick/prize/exchange",
            "a/task/v2/award/receive",
            "a/csd/comment/user/add",
        ] {
            for method in ["GET", "POST", "PUT"] {
                assert_eq!(route(path, method), None, "{method} {path}");
            }
        }
        let search = Url::parse(crate::FIREFLY_SEARCH_URL).unwrap();
        assert_eq!(allowed_route(&search, "GET"), Some(RouteKind::Vehicle));
        assert_eq!(allowed_route(&search, "POST"), None);
    }

    #[test]
    fn onvo_and_firefly_vehicle_routes_are_get_only() {
        for host in ["icar.onvo.cn", "icar.firefly.com.cn"] {
            let route = |path: &str, method: &str| {
                let url = format!("https://{host}{path}");
                allowed_route(&Url::parse(&url).unwrap(), method)
            };
            assert_eq!(
                route("/api/1/poseidon/switch/cars", "GET"),
                Some(RouteKind::Vehicle)
            );
            assert_eq!(
                route("/api/2/rvs/vehicle/car-1/status", "GET"),
                Some(RouteKind::Vehicle)
            );
            for path in [
                "/api/1/poseidon/switch/cars",
                "/api/2/rvs/vehicle/car-1/status",
                "/api/1/poseidon/vehicle/car-1/info",
                "/api/2/rvs/vehicle/car-1/command/lock_doors",
                "/api/1/vehicle/car-1/alarm_for_app",
            ] {
                assert_eq!(route(path, "POST"), None, "{host}{path}");
            }
        }
    }

    #[test]
    fn bills_can_be_read_with_the_login_but_not_paid() {
        let route = |path: &str| {
            let url = format!("{GATEWAY_ORIGIN}/moat/2000158/v1/app/{path}");
            allowed_route(&Url::parse(&url).unwrap(), "POST")
        };
        assert!(["bill/list", "bill/detail"]
            .map(route)
            .iter()
            .all(Option::is_some));
        for path in [
            "bill/get/pay/order",
            "bill/get/pay/link",
            "bill/manage/prepayment",
            "open/authorized",
            "baas/payment-consent",
        ] {
            assert_eq!(route(path), None, "{path}");
        }
        // Of the orders of ONVO and Firefly only the list.
        for gateway in ["/moat/1100023", "/firefly/moat/2001399"] {
            let orders = |path: &str| {
                let url = format!("{GATEWAY_ORIGIN}{gateway}/n/a/oip/{path}");
                allowed_route(&Url::parse(&url).unwrap(), "POST")
            };
            assert!(orders("serviceOrder/getTabOrder").is_some());
            assert!(orders("aggr/remove").is_none());
        }
        // Of the benefits only the overview.
        let benefits = |path: &str| {
            let url = format!("{GATEWAY_ORIGIN}/moat/1100367/api/v1/otd/car/consumer/order/{path}");
            allowed_route(&Url::parse(&url).unwrap(), "POST")
        };
        assert!(benefits("service/v3/init").is_some());
        assert!(benefits("service/v3/cancel").is_none());
        let benefits = |path: &str, method: &str| {
            let url = format!("{GATEWAY_ORIGIN}/moat/2001257/n/a/equity/{path}?vehicleId=1");
            allowed_route(&Url::parse(&url).unwrap(), method)
        };
        let list = "center/getCardEquityList";
        assert_eq!(benefits(list, "GET"), Some(RouteKind::Gateway));
        assert_eq!(benefits(list, "POST"), None);
        assert_eq!(benefits("transfer/apply_v2", "GET"), None);
    }

    #[test]
    fn a_swap_order_can_be_read_with_the_login_but_not_changed() {
        use nio_auth::Brand::{Firefly, Nio, Onvo};
        for brand in [Nio, Onvo, Firefly] {
            let order = crate::swap_order_url(brand, "123456");
            let route = |path: &str, method: &str| {
                let url = order.replace("/order/123456", path);
                allowed_route(&Url::parse(&url).unwrap(), method)
            };
            assert_eq!(route("/order/123456", "GET"), Some(RouteKind::Vehicle));
            for (path, method) in [
                ("/order/123456", "POST"),
                ("/order/123456/pay", "GET"),
                ("/order/", "GET"),
                ("/order/discounts-price", "GET"),
                ("/scan", "GET"),
                ("", "POST"),
            ] {
                assert_eq!(route(path, method), None, "{brand:?} {method} {path}");
            }
        }
    }

    #[test]
    fn workshop_orders_can_be_read_with_the_login_but_not_changed() {
        for gateway in ["101684", "1100420", "2000135"] {
            let route = |path: &str, method: &str| {
                let url = format!("{GATEWAY_ORIGIN}/moat/{gateway}/v1/{path}");
                allowed_route(&Url::parse(&url).unwrap(), method)
            };
            for path in [
                "orders/123456",
                "repair/maintenance-requirements-detail/MAI1/new",
            ] {
                assert_eq!(route(path, "GET"), Some(RouteKind::Gateway), "{path}");
                assert_eq!(route(path, "POST"), None, "{path}");
            }
            for path in [
                "orders",
                "orders/init-infos",
                "orders/cancel/123456",
                "repair/maintenance/confirm",
                "pay-order/create",
            ] {
                assert_eq!(route(path, "GET"), None, "{path}");
                assert_eq!(route(path, "POST"), None, "{path}");
            }
        }
    }
}
