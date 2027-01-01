//! Several tasks write at the same time: one has to wait for the other, and nothing gets lost.
//! Nor does one order that cannot be booked keep the others out.

use nio_store::Store;
use serde_json::json;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn orders_to_book(name: &str) -> (PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("nio-busy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_file(&dir.join("nio-mate.db")).unwrap();
    let orders: Vec<_> = (0..20)
        .map(|n| {
            json!({
                "orderType": "pe_shaman_change", "orderNo": format!("A{n}"), "vehicleId": "a",
                "createTime": 1_760_000_000 + n * 86_400, "orderStatus": "100",
                "orderStatusName": "已完成", "resourceAddress": "Station", "priceCash": "80",
            })
        })
        .collect();
    store.record_orders_to_db("p", &orders, 1).unwrap();
    (dir, store)
}

/// Another task writes for this long; returns once it has begun.
fn write_elsewhere(dir: &std::path::Path, long: Duration) -> std::thread::JoinHandle<()> {
    let file = dir.join("nio-mate.db");
    let (began, begins) = mpsc::channel();
    let task = std::thread::spawn(move || {
        let other = Store::open_file(&file).unwrap();
        let conn = other.connection();
        conn.execute_batch(
            "BEGIN IMMEDIATE; INSERT OR REPLACE INTO global_settings VALUES ('language', '1', 1);",
        )
        .unwrap();
        began.send(()).unwrap();
        std::thread::sleep(long);
        conn.execute_batch("COMMIT").unwrap();
    });
    begins.recv().unwrap();
    task
}

#[test]
fn swaps_wait_for_another_task_that_writes() {
    let (dir, store) = orders_to_book("wait");
    let other = write_elsewhere(&dir, Duration::from_millis(300));
    let booked = store.sync_swap_orders_from_db("p", "a", 2).unwrap();
    other.join().unwrap();
    assert_eq!((booked.upserted, booked.ignored), (20, 0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn swaps_that_cannot_be_written_are_an_error() {
    let (dir, store) = orders_to_book("error");
    let other = write_elsewhere(&dir, Duration::from_millis(600));
    let patience = Duration::from_millis(50);
    store.connection().busy_timeout(patience).unwrap();
    let booked = store.sync_swap_orders_from_db("p", "a", 2);
    other.join().unwrap();
    assert!(booked.is_err(), "not reported as orders to ignore");
    assert_eq!(
        store
            .sync_swap_orders_from_db("p", "a", 3)
            .unwrap()
            .upserted,
        20
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_session_that_cannot_be_read_keeps_no_other_order_out() {
    let (dir, store) = orders_to_book("unreadable");
    let booked = store.sync_swap_orders_from_db("p", "a", 2).unwrap();
    assert_eq!(booked.upserted, 20);
    let sessions = "DELETE FROM energy_sessions WHERE id = 'swap:p:a:A7';
        UPDATE energy_sessions SET duration_min = 'x' WHERE id = 'swap:p:a:A3';";
    store.connection().execute_batch(sessions).unwrap();
    // What it costs is worked out afterwards, from all sessions; that still fails.
    let _ = store.sync_swap_orders_from_db("p", "a", 3);
    let count = "SELECT COUNT(*) FROM energy_sessions";
    let count: i64 = store
        .connection()
        .query_row(count, [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 20, "A7 is there again");
    std::fs::remove_dir_all(dir).unwrap();
}
