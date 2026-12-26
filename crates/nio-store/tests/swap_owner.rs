use nio_store::Store;
use serde_json::{json, Value};

fn order(number: &str, vehicle: Option<&str>, at: i64) -> Value {
    json!({
        "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": vehicle, "createTime": at,
        "orderStatus": "100", "orderStatusName": "已完成", "resourceAddress": "Station",
        "priceCash": "80",
    })
}

#[test]
fn swap_orders_belong_to_the_car_they_name() {
    let dir = std::env::temp_dir().join(format!("nio-owner-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let orders = [
        order("A1", Some("a"), 1_760_000_000),
        order("A2", Some("a"), 1_760_100_000),
        order("B1", Some("b"), 1_760_200_000),
        order("X1", None, 1_760_300_000),
    ];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    let swaps = |vehicle: &str| {
        let list = store.list_energy_sessions("p", vehicle, None).unwrap();
        let mut numbers: Vec<_> = list
            .sessions
            .into_iter()
            .map(|s| (s.order_no.unwrap(), s.cost, s.notes))
            .collect();
        numbers.sort_by(|x, y| x.0.cmp(&y.0));
        numbers
    };
    let plain = |number: &str| (number.to_string(), Some(80.0), None);

    // What earlier versions left behind: every order on the selected car, one edited by hand.
    for number in ["A1", "A2", "B1"] {
        store
            .connection()
            .execute(
                "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at,
                    start_soc, order_no, order_cost, manual_cost, notes, cost, created_at, updated_at)
                 VALUES ('swap:p:b:' || ?1, 'p', 'b', 'swap', 'swap_order', 1, 20, ?1, 80,
                    CASE ?1 WHEN 'A2' THEN 5 END, CASE ?1 WHEN 'A2' THEN 'voucher' END, 80, 0, 0)",
                [number],
            )
            .unwrap();
    }
    store.ensure_energy_backfilled("p", "b", 2).unwrap();
    assert_eq!(swaps("b"), [plain("B1"), plain("X1")]);
    let edited = ("A2".to_string(), Some(5.0), Some("voucher".to_string()));
    assert_eq!(swaps("a"), [plain("A1"), edited.clone()]);
    let moved = store.get_energy_session("p", "a", "swap:p:a:A1").unwrap();
    assert_eq!(moved.unwrap().session.start_soc, None, "read from car b");

    // A later order reaches its car even while the other one is selected.
    let next = [order("A3", Some("a"), 1_760_400_000)];
    store.record_orders_to_db("p", &next, 3).unwrap();
    store.sync_swap_orders_from_db("p", "b", 3).unwrap();
    assert_eq!(swaps("a"), [plain("A1"), edited, plain("A3")]);
    assert_eq!(swaps("b").len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_default_scope_is_not_counted_next_to_real_cars() {
    let dir = std::env::temp_dir().join(format!("nio-cars-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    store
        .record_orders_to_db("p", &[order("A1", Some("a"), 1_760_000_000)], 1)
        .unwrap();
    // Orders synced before a car was chosen are booked on `default`.
    store.sync_swap_orders_from_db("p", "default", 1).unwrap();
    assert_eq!(store.recorded_vehicles("p").unwrap(), ["default"]);
    store.sync_swap_orders_from_db("p", "a", 2).unwrap();
    assert_eq!(store.recorded_vehicles("p").unwrap(), ["a"]);
    std::fs::remove_dir_all(dir).unwrap();
}
