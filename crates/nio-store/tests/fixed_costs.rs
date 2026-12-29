use nio_store::fixed_costs::FixedCosts;
use nio_store::Store;
use serde_json::{json, Value};

#[test]
fn entered_costs_reach_the_statistics_and_bad_ones_change_nothing() {
    let dir = std::env::temp_dir().join(format!("nio-fixed-costs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let save = |value: Value| {
        let costs: FixedCosts = serde_json::from_value(value).unwrap();
        store.save_fixed_costs("p", "a", costs, 1)
    };
    let rent = json!({"kind": "battery", "amount": 728, "per": "month", "from": "2024-03-15"});
    let fuel = json!({"litersPer100Km": 8.5, "pricePerLiter": 7.6, "province": null});
    let saved = save(json!({"pickedUp": "2024-03-15", "costs": [rent], "fuel": fuel})).unwrap();
    assert_eq!(serde_json::to_value(&saved).unwrap()["fuel"], fuel);
    let counted = |car| store.vehicle_statistics("p", car, 2).unwrap().fixed_costs;
    assert_eq!(counted("a"), saved);
    assert_eq!(counted("b"), FixedCosts::default(), "another car");

    let bad = |field: &str, value: Value| {
        let mut entry = json!({"kind": "insurance", "amount": 6000, "per": "year", "from": "2025-03-15", "to": "2026-03-14"});
        entry[field] = value;
        save(json!({"costs": [entry]})).is_err()
    };
    assert!(bad("amount", json!(0)));
    assert!(bad("from", json!("2025-02-30")));
    assert!(bad("from", json!("0202-03-15")));
    assert!(bad("to", json!("2025-03-14")), "ends before it starts");
    assert!(bad("kind", json!("other")), "needs a name");
    assert!(save(json!({"pickedUp": "2024", "costs": []})).is_err());
    let free = json!({"litersPer100Km": 8.5, "pricePerLiter": 0});
    assert!(save(json!({"costs": [], "fuel": free})).is_err());
    assert_eq!(counted("a"), saved);
    // Only the price by hand: the rest follows the model of the car.
    let price = json!({"litersPer100Km": null, "pricePerLiter": 7.6, "province": null});
    let saved = save(json!({"costs": [], "fuel": price})).unwrap();
    assert_eq!(serde_json::to_value(&saved).unwrap()["fuel"], price);
    assert_eq!(counted("a"), saved);
    std::fs::remove_dir_all(dir).unwrap();
}
