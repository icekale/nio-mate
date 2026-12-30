use nio_store::battery_rent::{RentBill, RentBills};
use nio_store::fixed_costs::FixedCosts;
use nio_store::Store;
use serde_json::{json, Value};

const DAY: i64 = 86_400_000;
/// 2026-12-30 in Shanghai.
const NOW: i64 = 1_798_560_000_000;

fn bill(vin: &str, from: &str, to: &str, amount: f64, wallet: bool) -> Option<RentBill> {
    let (vin, from, to) = (vin.to_string(), from.to_string(), to.to_string());
    Some(RentBill {
        vin,
        from,
        to,
        amount,
        wallet,
    })
}

#[test]
fn bills_fill_in_the_rent_until_the_owner_enters_another() {
    let dir = std::env::temp_dir().join(format!("nio-battery-rent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let order = |number: &str, car: &str| {
        json!({"orderType": "nsom_so_maintenance", "orderNo": number, "vehicleId": car,
            "vinCode": format!("VIN-{car}"), "createTime": 1_760_000_000})
    };
    let orders = [order("1", "new"), order("2", "sold"), order("3", "own")];
    store.record_orders_to_db("p", &orders, 1).unwrap();
    let mut bills = RentBills {
        asked_at: NOW,
        checked_at: NOW,
        bills: [
            bill("VIN-new", "2026-11-02", "2026-12-01", 1068.0, true),
            bill("VIN-new", "2026-10-02", "2026-11-01", 1068.0, false),
            bill("VIN-sold", "2026-04-06", "2026-05-05", 1068.0, false),
            // Handed back early.
            bill("VIN-sold", "2026-05-06", "2026-06-02", 982.45, false),
            None,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, bill)| (i.to_string(), bill))
        .collect(),
    };
    store.save_rent_bills("p", "nio", &bills, NOW).unwrap();
    let rent = |car: &str| -> Vec<Value> {
        let costs = store.vehicle_statistics("p", car, NOW).unwrap().fixed_costs;
        let costs = costs.costs.iter();
        costs
            .map(|cost| json!([cost.from, cost.to, cost.amount, cost.bill]))
            .collect()
    };
    let november = json!(["2026-11-02", "2026-12-01", 1068.0, "wallet"]);
    let december = json!(["2026-12-02", "2027-01-01", 1068.0, "expected"]);
    let october = json!(["2026-10-02", "2026-11-01", 1068.0, "billed"]);
    assert_eq!(rent("new"), [october.clone(), november.clone(), december]);
    assert_eq!(
        rent("sold"),
        [
            json!(["2026-04-06", "2026-05-05", 1068.0, "billed"]),
            json!(["2026-05-06", "2026-06-02", 982.45, "billed"]),
        ],
        "nothing is expected after it ended"
    );
    assert!(rent("own").is_empty());
    // Found among the other brand's as well: each bill counts once.
    store.save_rent_bills("p", "onvo", &bills, NOW).unwrap();
    assert_eq!(rent("new").len(), 3);
    store
        .save_rent_bills("p", "onvo", &RentBills::default(), NOW)
        .unwrap();

    // Saved from the page together with the bills: only what was entered is kept.
    let mut page = store.fixed_costs("p", "new").unwrap();
    let entered = json!({"kind": "battery", "amount": 990, "per": "month", "from": "2026-11-17"});
    let entered: FixedCosts = serde_json::from_value(json!({"costs": [entered]})).unwrap();
    page.costs.extend(entered.costs);
    store.save_fixed_costs("p", "new", page, 1).unwrap();
    let expected = [
        json!(["2026-11-17", null, 990.0, null]),
        october.clone(),
        json!(["2026-11-02", "2026-11-16", 534.0, "wallet"]),
    ];
    assert_eq!(rent("new"), expected);
    store
        .save_fixed_costs("p", "new", FixedCosts::default(), 1)
        .unwrap();
    assert_eq!(rent("new").len(), 3, "the bills count again");

    // The bill that was expected never came.
    bills.checked_at = NOW + 10 * DAY;
    store.save_rent_bills("p", "nio", &bills, NOW).unwrap();
    assert_eq!(rent("new"), [october, november]);
    std::fs::remove_dir_all(dir).unwrap();
}
