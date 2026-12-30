use nio_store::swap_perk::{PerkPer, SwapPerk};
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
    let bills = store.vehicle_statistics("p", "a", 2).unwrap().bills;
    assert_eq!(bills.iter().filter_map(|bill| bill.cost).sum::<f64>(), 90.0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn free_swaps_are_counted_within_the_year_or_month_they_belong_to() {
    let dir = std::env::temp_dir().join(format!("nio-swap-perk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    // 2025-10-09 to 2026-10-10, one of them paid.
    let orders: Vec<Value> = [
        (0, true),
        (223, true),
        (300, false),
        (365, true),
        (366, true),
    ]
    .iter()
    .map(|(day, free)| {
        let mut order = swap(&day.to_string(), "示例服务区", *day, "100");
        order["isRight"] = json!(free);
        order
    })
    .collect();
    store.record_orders_to_db("p", &orders, 1).unwrap();
    store.sync_swap_orders_from_db("p", "a", 1).unwrap();
    let now = (1_760_000_000 + 370 * DAY) * 1000;
    let left = |count, per, from: Option<&str>| {
        let from = from.map(str::to_string);
        let perk = SwapPerk {
            count,
            per,
            from,
            highway_only: true,
        };
        store.save_swap_perk("p", "a", Some(&perk), now)?;
        let found = store.swap_perk("p", "a", now)?.unwrap();
        Ok::<_, nio_store::StoreError>((found.used, found.left, found.first, found.last))
    };
    let days = |first: &str, last: &str| (Some(first.to_string()), Some(last.to_string()));

    let (first, last) = days("2026-05-20", "2027-05-19");
    let year = left(Some(12), PerkPer::Year, Some("2025-05-20")).unwrap();
    assert_eq!(year, (3, Some(9), first, last));
    let (first, last) = days("2025-12-01", "2026-11-30");
    let year = left(Some(2), PerkPer::Year, Some("2024-12-01")).unwrap();
    assert_eq!(year, (3, Some(0), first, last));
    let (first, last) = days("2026-10-01", "2026-10-31");
    let month = left(Some(4), PerkPer::Month, None).unwrap();
    assert_eq!(month, (2, Some(2), first, last));
    assert_eq!(
        left(None, PerkPer::Year, None).unwrap(),
        (4, None, None, None)
    );
    assert!(left(Some(12), PerkPer::Year, None).is_err());
    assert!(left(Some(0), PerkPer::Month, None).is_err());

    store.save_swap_perk("p", "a", None, now).unwrap();
    assert!(store.swap_perk("p", "a", now).unwrap().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}
