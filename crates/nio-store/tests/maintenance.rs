use nio_store::maintenance::MaintenanceBill;
use nio_store::Store;
use serde_json::{json, Value};

fn order(number: &str, car: &str, status: &str, day: i64) -> Value {
    json!({
        "orderType": "nsom_so_maintenance", "orderNo": number, "vehicleId": car,
        "createTime": 1_760_000_000 + day * 86_400, "orderStatusName": status,
        "extendInfo": {
            "total_fee": "总费用¥ %s",
            "dealer_info": {"dealer_name": "Workshop"},
            "order_finish_info": {"finish_time": 1_760_000_000 + (day + 1) * 86_400},
            "maintenance_requirement": {"polymerization_maintenance_requirements": [
                {"code": "20010000", "description": "保养"}
            ]},
        },
    })
}

#[test]
fn workshop_visits_keep_the_cost_entered_for_them() {
    let dir = std::env::temp_dir().join(format!("nio-maintenance-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let orders = [
        order("1", "a", "服务已完成", 0),
        order("2", "a", "服务已取消", 5),
        order("3", "a", "服务进行中", 10),
        order("4", "b", "服务已完成", 20),
    ];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    let records = store.maintenance("p", "a").unwrap();
    let seen: Vec<_> = records
        .iter()
        .map(|r| (r.order_no.as_str(), r.day.as_str(), r.finished, r.cost))
        .collect();
    assert_eq!(
        seen,
        [
            ("3", "2025-10-20", false, None),
            ("1", "2025-10-10", true, None)
        ]
    );
    assert_eq!(records[1].items, ["保养"]);
    assert_eq!(records[1].shop.as_deref(), Some("Workshop"));

    let save = |number: &str, cost| store.save_maintenance_cost("p", "a", number, cost, 2);
    assert!(save("4", Some(10.0)).is_err(), "another car");
    assert!(save("1", Some(-1.0)).is_err());
    assert_eq!(save("1", Some(880.5)).unwrap()[1].cost, Some(880.5));
    // Orders are read again every day; what was entered stays.
    store.record_orders_to_db("p", &orders, 3).unwrap();
    let counted = store.vehicle_statistics("p", "a", 4).unwrap().maintenance;
    let counted: Vec<_> = counted.iter().map(|r| (&r.order_no[..], r.cost)).collect();
    assert_eq!(counted, [("1", Some(880.5))]);
    assert_eq!(save("1", None).unwrap()[1].cost, None);

    // Only finished orders are looked up; one without an amount again the next day.
    const DAY: i64 = 86_400_000;
    let unread = |now: i64| store.unread_bills("p", "a", now).unwrap();
    assert_eq!(unread(DAY), ["1"]);
    store.save_bill("p", "a", "1", None, DAY).unwrap();
    assert!(unread(DAY + 1).is_empty());
    assert_eq!(unread(2 * DAY), ["1"]);
    let bill = MaintenanceBill {
        paid: 0.0,
        deducted: 455.5,
    };
    store.save_bill("p", "a", "1", Some(bill), 2 * DAY).unwrap();
    assert!(unread(9 * DAY).is_empty());
    let read = store.maintenance("p", "a").unwrap().remove(1);
    assert_eq!((read.cost, read.bill), (Some(0.0), Some(bill)));
    assert_eq!(save("1", Some(3200.0)).unwrap()[1].cost, Some(3200.0));
    assert_eq!(save("1", None).unwrap()[1].cost, Some(0.0));
    std::fs::remove_dir_all(dir).unwrap();
}
