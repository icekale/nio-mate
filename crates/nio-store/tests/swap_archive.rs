use nio_store::swap_payments::SwapPayment;
use nio_store::swap_perk::{NioPerk, NioPerkAnswer, SwapPerks};
use nio_store::Store;
use serde_json::{json, Value};

const DAY: i64 = 86_400;

fn swap(number: &str, station: &str, day: i64, price: &str) -> Value {
    json!({
        "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "a", "priceCash": price,
        "createTime": 1_760_000_000 + day * DAY, "orderStatus": "100",
        "orderStatusName": "已完成", "resourceAddress": station,
    })
}

#[test]
fn one_station_keeps_one_place_however_it_is_spelled() {
    let dir = std::env::temp_dir().join(format!("nio-swap-archive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let orders = [
        swap("1", "城北体育中心", 0, "90"),
        swap("2", "蔚来换电站 城北体育中心", 8, "80.5"),
        swap("3", "万达广场 蔚来换电站", 9, "70"),
    ];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    store.sync_swap_orders_from_db("p", "a", 1).unwrap();
    let stations = || store.swap_archive("p", "a").unwrap().stations;

    let seen: Vec<_> = stations()
        .into_iter()
        .map(|s| (s.name, s.count, s.cost))
        .collect();
    let expected = [("城北体育中心", 2, 170.5), ("万达广场", 1, 70.0)];
    assert_eq!(
        seen,
        expected.map(|(name, n, cost)| (name.to_string(), n, cost))
    );
    // The other pages count stations by the same names.
    let bills = store.vehicle_statistics("p", "a", 2).unwrap().bills;
    assert_eq!(bills[1].place.as_deref(), Some("城北体育中心"));

    let unlocated = |now| store.unlocated_stations("p", "a", now).unwrap();
    assert_eq!(unlocated(2), ["城北体育中心", "万达广场"]);
    let found = |name, point, now| {
        store
            .save_station_lookup("p", "a", name, point, now)
            .unwrap()
    };
    found("城北体育中心", None, 2);
    found("万达广场", Some((31.2, 121.5)), 2);
    assert!(unlocated(3).is_empty());
    assert_eq!(unlocated(2 + 30 * DAY * 1000), ["城北体育中心"]);

    let mark = |name, point| store.mark_station("p", "a", name, point, 4);
    assert!(mark("没去过的站", Some((30.4, 120.6))).is_err());
    assert!(mark("城北体育中心", Some((130.4, 120.6))).is_err());
    mark("城北体育中心", Some((30.4, 120.6))).unwrap();
    // A later lookup does not move what the owner marked.
    found("蔚来换电站 城北体育中心", Some((1.0, 1.0)), 5);
    let marked = &stations()[0];
    assert_eq!((marked.lat, marked.source), (Some(30.4), Some("manual")));
    assert_eq!(stations()[1].source, Some("nio"));
    mark("城北体育中心", None).unwrap();
    assert_eq!(unlocated(6), ["城北体育中心"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_swap_covered_by_benefits_costs_nothing_and_shows_what_it_saved() {
    let dir = std::env::temp_dir().join(format!("nio-free-swaps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let mut free = swap("2", "万达广场", 8, "140.18");
    free["isRight"] = json!(true);
    free["payDesc"] = json!("¥ 140.18 + 车主权益支付");
    let orders = [swap("1", "万达广场", 0, "90"), free];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    store.sync_swap_orders_from_db("p", "a", 1).unwrap();

    let archive = store.swap_archive("p", "a").unwrap();
    let seen: Vec<_> = archive.swaps.iter().map(|s| (s.cost, s.saved)).collect();
    assert_eq!(seen, [(Some(90.0), None), (Some(0.0), Some(140.18))]);
    assert_eq!(archive.stations[0].cost, 90.0);
    let stats = store.vehicle_statistics("p", "a", 2).unwrap();
    let spent: f64 = stats.bills.iter().filter_map(|bill| bill.cost).sum();
    assert_eq!(spent, 90.0);
    assert_eq!(
        stats.months.iter().map(|m| m.swap_saved).sum::<f64>(),
        140.18
    );
    let days: Vec<_> = stats.days.iter().map(|day| day.swap_saved).collect();
    assert_eq!(days, [0.0, 140.18]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// NIO lists the twelve swaps away from home of such an owner, and the full price in every order.
#[test]
fn free_swaps_for_life_are_known_from_what_was_paid() {
    let dir = std::env::temp_dir().join(format!("nio-lifetime-swaps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let mut listed = swap("1", "示例服务区", 0, "60");
    listed["isRight"] = json!(true);
    let mut later = swap("7", "示例服务区", 12, "70");
    later["isRight"] = json!(true);
    let mut cancelled = swap("5", "万达广场", 9, "100");
    cancelled["orderStatusName"] = json!("已取消");
    let orders = [
        listed,
        swap("2", "万达广场", 1, "120.86"),
        swap("3", "万达广场", 2, "131.35"),
        swap("4", "万达广场", 3, "90"),
        cancelled,
        swap("6", "万达广场", 10, "0"),
        later,
    ];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    store.sync_swap_orders_from_db("p", "a", 1).unwrap();
    let now = (1_760_000_000 + 20 * DAY) * 1000;
    let away = NioPerk {
        name: "全年异地加电".to_string(),
        total: Some(12),
        used: 1,
        first: None,
        last: None,
    };
    let answer = NioPerkAnswer {
        at: now,
        perk: Some(away),
        ..Default::default()
    };
    store.save_nio_perk("p", "a", &answer).unwrap();
    let perk = || {
        let perk = store.swap_perk("p", "a", now).unwrap().unwrap();
        (perk.name, perk.left, perk.used)
    };
    assert_eq!(perk(), ("全年异地加电".to_string(), Some(11), 1));

    let wanted = |at| store.unread_swap_details("p", at).unwrap();
    let numbers = |at| {
        wanted(at)
            .into_iter()
            .map(|order| order.number)
            .collect::<Vec<_>>()
    };
    assert_eq!(numbers(now), ["7", "6", "4", "3", "2", "1"]);
    for order in wanted(now).into_iter().filter(|order| !order.read_payment) {
        store
            .save_swap_detail("p", &order.number, None, Some(50.0), now)
            .unwrap();
    }
    assert_eq!(numbers(now), ["4", "3", "2"]);
    let pay = |number: &str, paid: f64, by: Option<&str>, benefit: bool| {
        let payment = SwapPayment {
            paid,
            covered_by: by.map(str::to_string),
            benefit,
        };
        store
            .save_swap_detail("p", number, Some(payment), Some(60.0), now)
            .unwrap();
    };
    pay("2", 0.0, Some("终身免费换电权益"), true);
    pay("4", 50.0, Some("加电补贴"), false);
    store.save_payment("p", "3", None, now).unwrap();
    store.sync_swap_orders_from_db("p", "a", now).unwrap();
    // One without an answer is asked for again the next day.
    assert!(wanted(now + 1).is_empty());
    let tomorrow = now + DAY * 1000;
    assert_eq!(numbers(tomorrow), ["3"]);

    let swaps = store.swap_archive("p", "a").unwrap().swaps;
    let seen: Vec<_> = swaps.iter().map(|s| (s.cost, s.saved)).collect();
    let paid = |price| (Some(price), None);
    let free = |price| (Some(0.0), Some(price));
    assert_eq!(
        seen,
        [
            free(60.0),
            free(120.86),
            paid(131.35),
            (Some(50.0), Some(40.0)),
            paid(0.0),
            free(70.0),
        ]
    );
    // The later ones, with the subsidy and the benefit away from home, do not end it.
    assert_eq!(perk(), ("终身免费换电权益".to_string(), None, 3));
    pay("3", 131.35, None, false);
    assert_eq!(perk(), ("全年异地加电".to_string(), Some(11), 1));
    let stats = store.vehicle_statistics("p", "a", now).unwrap();
    let spent: f64 = stats.bills.iter().filter_map(|bill| bill.cost).sum();
    assert!((spent - 181.35).abs() < 0.001, "{spent}");
    // The same as the archive adds up to, also when a coupon only covered a part.
    let saved: f64 = stats.months.iter().map(|month| month.swap_saved).sum();
    assert!((saved - 290.86).abs() < 0.001, "{saved}");

    let mut shown = orders.clone();
    store.add_payments("p", &mut shown).unwrap();
    let paid = json!({"paid": 0.0, "coveredBy": "终身免费换电权益"});
    assert_eq!(shown[1]["payment"], paid);
    let paid = json!({"paid": 50.0, "coveredBy": "加电补贴"});
    assert_eq!(shown[3]["payment"], paid);
    assert_eq!(shown[2], orders[2]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Six swaps a month: the order list does not mark them, only the page of each order names them.
#[test]
fn a_swap_paid_with_the_benefit_of_the_month_is_taken_from_its_number() {
    let dir = std::env::temp_dir().join(format!("nio-monthly-swaps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let mut away = swap("3", "示例服务区", 12, "70");
    away["isRight"] = json!(true);
    let orders = [
        swap("1", "万达广场", 1, "120"),
        swap("2", "万达广场", 11, "120"),
        away,
    ];
    let at = |day: i64| (1_760_000_000 + day * DAY) * 1000;
    store.record_orders_to_db("p", &orders, at(13)).unwrap();
    store.sync_swap_orders_from_db("p", "a", at(13)).unwrap();
    let pay = |name: &str| {
        for number in ["1", "2"] {
            let payment = SwapPayment {
                paid: 0.0,
                covered_by: Some(name.to_string()),
                benefit: true,
            };
            store
                .save_swap_detail("p", number, Some(payment), Some(60.0), at(13))
                .unwrap();
        }
        store.sync_swap_orders_from_db("p", "a", at(13)).unwrap();
    };
    let perk = |name: &str, total: Option<i64>, used: i64| NioPerk {
        name: name.to_string(),
        total,
        used,
        first: None,
        last: total.map(|_| "2025-10-25".to_string()),
    };
    // Read after the first swap.
    let list = |perks: Vec<NioPerk>| {
        let list = SwapPerks {
            at: at(10),
            perks,
            ..Default::default()
        };
        store.save_swap_perks("p", "a", &list, at(10)).unwrap();
    };
    let shown = |day: i64| {
        let perk = store.swap_perk("p", "a", at(day)).unwrap();
        perk.map(|perk| (perk.name, perk.used, perk.left, perk.other))
    };
    let (month, year) = (perk("免费换电", Some(6), 1), perk("异地加电", Some(12), 3));
    for paid_with in ["免费换电权益", "终身免费换电权益(每月6次)"] {
        pay(paid_with);
        list(vec![year.clone(), month.clone()]);
        let expected = ("免费换电".to_string(), 2, Some(4), None);
        assert_eq!(shown(13), Some(expected), "{paid_with}");
        // The one away from home pays once those are used up.
        list(vec![perk("免费换电", Some(6), 5), year.clone()]);
        let expected = ("异地加电".to_string(), 4, Some(8), None);
        assert_eq!(shown(13), Some(expected), "{paid_with}");
    }
    // The month is over, and nobody has asked about the next one yet.
    list(vec![month.clone()]);
    pay("免费换电权益");
    assert_eq!(shown(40), None);
    // The list could not be read today. The other page does not know the swaps of a month.
    list(vec![month]);
    let answer = NioPerkAnswer {
        at: at(12),
        perk: Some(perk("全年异地加电", Some(12), 3)),
        ..Default::default()
    };
    store.save_nio_perk("p", "a", &answer).unwrap();
    assert_eq!(shown(13).unwrap().0, "免费换电");
    list(Vec::new());
    assert_eq!(shown(13).unwrap().0, "全年异地加电");
    // Another benefit than the one that is listed: as before.
    list(vec![year.clone()]);
    let other = Some("免费换电权益".to_string());
    let expected = ("异地加电".to_string(), 4, Some(8), other);
    assert_eq!(shown(13), Some(expected));
    list(vec![year, perk("终身免费换电", None, 0)]);
    let expected = ("终身免费换电".to_string(), 3, None, None);
    assert_eq!(shown(13), Some(expected));
    std::fs::remove_dir_all(dir).unwrap();
}
