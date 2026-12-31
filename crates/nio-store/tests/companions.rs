use nio_store::companions::ListedCar;
use nio_store::Store;
use serde_json::json;
use std::collections::BTreeSet;

const DAY: i64 = 86_400_000;
/// Midnight in Shanghai on 1 January 2026.
const JAN: i64 = 1_767_196_800_000;

fn listed(id: &str, name: &str) -> ListedCar {
    ListedCar {
        id: id.into(),
        name: name.into(),
        model: Some("ES8".into()),
        image: None,
    }
}

fn open(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nio-companions-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    (Store::open_file(&dir.join("nio-mate.db")).unwrap(), dir)
}

fn swap(store: &Store, car: &str, at: i64) {
    let sql = "INSERT INTO energy_sessions (id, profile, vehicle_id, kind, source, start_at, cost,
            created_at, updated_at) VALUES (?1, 'p', ?2, 'swap', 'swap_order', ?3, 80, 0, 0)";
    let row = (format!("{car}-{at}"), car, at);
    store.connection().execute(sql, row).unwrap();
}

#[test]
fn a_car_becomes_a_companion_when_it_leaves_and_not_when_its_account_signs_out() {
    let (store, dir) = open("leave");
    for car in ["sold", "kept", "onvo", "unknown"] {
        swap(&store, car, JAN);
    }
    let both = [listed("sold", "小白"), listed("kept", "ES9")];
    store.remember_cars("p", "nio", &both, true, 1).unwrap();
    let onvo = [listed("onvo", "L90")];
    store.remember_cars("p", "onvo", &onvo, true, 1).unwrap();
    // Sold: NIO's list has only the other one left. The ONVO account was signed out meanwhile.
    store
        .remember_cars("p", "nio", &both[1..], true, 2)
        .unwrap();
    let names = |current: &[&str]| -> Vec<_> {
        let current: BTreeSet<_> = current.iter().map(|id| id.to_string()).collect();
        let cars = store.companions("p", &current).unwrap().into_iter();
        let mut cars: Vec<_> = cars.map(|car| (car.id, car.name)).collect();
        cars.sort();
        cars
    };
    let sold = ("sold".to_string(), Some("小白".to_string()));
    // One that left before this app was there has no name.
    let unknown = ("unknown".to_string(), None);
    assert_eq!(names(&["kept"]), [sold, unknown.clone()]);
    // Bought back.
    store.remember_cars("p", "nio", &both, true, 3).unwrap();
    assert_eq!(names(&["kept", "sold"]), [unknown]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rent_and_insurance_end_with_the_last_record() {
    let (store, dir) = open("costs");
    let costs = json!({"pickedUp": "2025-10-15", "costs": [
        {"kind": "battery", "amount": 1000, "per": "month", "from": "2025-11-01"},
        {"kind": "insurance", "amount": 6000, "per": "year", "from": "2026-03-01"},
        {"kind": "other", "name": "贴膜", "amount": 3000, "per": "once", "from": "2025-10-20"},
    ]});
    let costs = serde_json::from_value(costs).unwrap();
    let mut costs = store.save_fixed_costs("p", "sold", costs, 1).unwrap();
    costs.end_at(JAN + 30 * DAY);
    let left: Vec<_> = costs
        .costs
        .iter()
        .map(|cost| (cost.amount, cost.to.as_deref()))
        .collect();
    assert_eq!(left, [(1000.0, Some("2026-01-31")), (3000.0, None)]);
    std::fs::remove_dir_all(dir).unwrap();
}
