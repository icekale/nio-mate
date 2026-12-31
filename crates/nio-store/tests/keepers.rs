//! The records of a car stay in one place, whichever account reads it.

use nio_store::companions::ListedCar;
use nio_store::Store;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const AT: i64 = 1_767_196_800_000;

fn open(name: &str) -> (Store, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nio-keepers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    (Store::open_data_dir(&dir).unwrap(), dir)
}

/// The accounts in the order they were added, each with its cars, and who reads which.
fn settle(store: &Store, accounts: &[(&str, &[&str])], readers: &[(&str, &str)]) -> String {
    let profiles: BTreeSet<_> = accounts.iter().map(|(who, _)| who.to_string()).collect();
    let mut listed = Vec::new();
    for (who, cars) in accounts {
        listed.extend(cars.iter().map(|car| (who.to_string(), car.to_string())));
    }
    let readers: BTreeMap<_, _> = readers
        .iter()
        .map(|(car, who)| (car.to_string(), who.to_string()))
        .collect();
    let keepers = store
        .settle_keepers(&profiles, &listed, &readers, AT)
        .unwrap();
    keepers.get("es6").cloned().unwrap_or_default()
}

fn position(store: &Store, who: &str, at: i64) {
    let position = json!({
        "profile": who, "vehicleId": "es6", "ts": at, "lat": 31.0, "lng": 121.5, "soc": 60,
        "mileage": 1000, "vehicleState": 1,
    });
    let position = serde_json::from_value(position).unwrap();
    store.record_vehicle_log(&position).unwrap();
}

fn order(number: &str, at: i64) -> serde_json::Value {
    json!({
        "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "es6", "priceCash": "80",
        "createTime": at / 1000, "orderStatus": "100", "orderStatusName": "已完成",
    })
}

#[test]
fn an_update_goes_on_with_the_records_that_were_shown_before() {
    let (store, dir) = open("update");
    // Both accounts had the car. The first one kept its records until its login ended; the other
    // one, which ordered later, only has a swap.
    position(&store, "me", AT);
    let swap = [order("1", AT + 1)];
    store.record_orders_to_db("family", &swap, 1).unwrap();
    store.sync_swap_orders_from_db("family", "es6", 1).unwrap();
    let both: [(&str, &[&str]); 2] = [("me", &["es6"]), ("family", &["es6"])];
    assert_eq!(settle(&store, &both, &[("es6", "family")]), "me");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_car_that_already_began_anew_with_another_account_stays_as_it_was() {
    let (store, dir) = open("split");
    position(&store, "me", AT);
    position(&store, "family", AT + 1);
    // `me` does not have it any more.
    let accounts: [(&str, &[&str]); 2] = [("me", &[]), ("family", &["es6"])];
    assert_eq!(settle(&store, &accounts, &[("es6", "family")]), "family");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_car_keeps_one_history_and_counts_what_every_account_paid_for_it() {
    let (store, dir) = open("move");
    let listed = [ListedCar {
        id: "es6".into(),
        name: "小白".into(),
        model: None,
        image: None,
    }];
    position(&store, "me", AT);
    store
        .record_orders_to_db("me", &[order("1", AT)], 1)
        .unwrap();
    let mine: [(&str, &[&str]); 1] = [("me", &["es6"])];
    assert_eq!(settle(&store, &mine, &[("es6", "me")]), "me");
    store.remember_cars("me", "nio", &listed, true, AT).unwrap();
    store.sync_swap_orders_from_db("me", "es6", 1).unwrap();

    // Handed to the family: the records stay, and are nobody's former car.
    let accounts: [(&str, &[&str]); 2] = [("me", &[]), ("family", &["es6"])];
    assert_eq!(settle(&store, &accounts, &[("es6", "family")]), "me");
    store.remember_cars("me", "nio", &[], true, AT + 1).unwrap();
    store
        .remember_cars("family", "nio", &listed, true, AT + 1)
        .unwrap();
    let current = BTreeSet::from(["es6".to_string()]);
    let former = |who: &str, current| store.companions(who, current).unwrap().len();
    assert_eq!((former("me", &current), former("family", &current)), (0, 0));

    // The next swap is an order of the family, and is booked next to the first.
    let next = [order("2", AT + 86_400_000)];
    store.record_orders_to_db("family", &next, 2).unwrap();
    store.sync_swap_orders_from_db("family", "es6", 2).unwrap();
    let swaps = store.swap_archive("me", "es6").unwrap().swaps;
    let costs: Vec<_> = swaps.iter().map(|swap| swap.cost).collect();
    assert_eq!(costs, [Some(80.0), Some(80.0)]);
    assert!(store
        .swap_archive("family", "es6")
        .unwrap()
        .swaps
        .is_empty());

    // Sold from there: a former car of the family, with everything since the beginning.
    settle(&store, &[("me", &[]), ("family", &[])], &[]);
    store
        .remember_cars("family", "nio", &[], true, AT + 2)
        .unwrap();
    let none = BTreeSet::new();
    assert_eq!(former("me", &none), 0);
    let sold = store.companions("family", &none).unwrap();
    assert_eq!((sold[0].profile.as_str(), sold[0].first_at), ("me", AT));
    assert_eq!(sold[0].name.as_deref(), Some("小白"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_backup_made_while_the_car_was_in_another_account_comes_back_into_its_history() {
    let (old, first) = open("backup-old");
    let (new, second) = open("backup-new");
    for minute in 0..4 {
        position(&old, "me", AT + minute * 300_000);
    }
    old.record_orders_to_db("me", &[order("1", AT)], 1).unwrap();
    old.sync_swap_orders_from_db("me", "es6", 1).unwrap();
    old.record_checkin_history(Some("me"), "2026-01-01", true, 1, "auto", 1)
        .unwrap();
    let backup = old.export_vehicle("me", "me", "es6").unwrap();

    // Here the family has the car and its records.
    new.import_vehicle("family", "family", "es6", &backup, None)
        .unwrap();
    assert_eq!(new.list_drives("family", "es6", None).unwrap().len(), 1);
    let swaps = new.list_energy_sessions("family", "es6", None).unwrap();
    assert!(swaps.sessions.iter().any(|s| s.id == "swap:family:es6:1"));
    let checkins = new.read_checkin_history(Some("family"), 9).unwrap();
    assert!(checkins.is_empty(), "those were of the other account");
    for dir in [first, second] {
        std::fs::remove_dir_all(dir).unwrap();
    }
}
