use nio_mated::monthly_report::{tick, Job, Progress};
use nio_mated::vehicle_alerts::DispatchOptions;
use nio_store::Store;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// Midnight in Shanghai on 1 March 2026.
const MARCH: i64 = 1_772_294_400_000;

/// Refuses the first request and takes the others.
fn webhook() -> (String, Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    let (seen, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let mut buf = [0u8; 4096];
            let mut text = String::new();
            while !text.contains('}') {
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                text.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
            seen.send(text).unwrap();
            let status = if i == 0 { "500 Error" } else { "200 OK" };
            let answer = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (url, requests)
}

fn job(root: &Path, settings: &[(&str, &str)]) -> Job {
    std::fs::create_dir_all(root).unwrap();
    let store = Store::open_data_dir(root).unwrap();
    let sql = "INSERT INTO drives (id, profile, vehicle_id, start_at, end_at, distance_km,
            duration_min) VALUES ('d', 'p', 'a', ?1, ?1, 81.0, 60)";
    store
        .connection()
        .execute(sql, [MARCH - 24 * HOUR])
        .unwrap();
    let mut options = DispatchOptions::from_lookup(|key| {
        let setting = settings.iter().find(|(name, _)| *name == key);
        setting.map(|(_, value)| value.to_string())
    });
    options.desktop_notify_file = Some(root.join("notices.json"));
    Job {
        account: None,
        db_dir: root.to_path_buf(),
        account_dir: root.to_path_buf(),
        profile: "p".into(),
        vehicle_id: Some("a".into()),
        cars: vec![("a".into(), "ES6".into())],
        options,
    }
}

fn notices(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("notices.json")).unwrap_or("[]".into());
    let items: Vec<Value> = serde_json::from_str(&text).unwrap();
    let title = |item: &Value| item["title"].as_str().unwrap().to_string();
    items.iter().map(title).collect()
}

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nio-monthly-{name}-{}", nio_auth::random_uuid()))
}

#[tokio::test]
async fn the_report_comes_once_on_the_first_after_the_orders_and_reaches_every_channel() {
    let root = temp("once");
    let (url, requests) = webhook();
    let job = job(&root, &[("NIO_NOTIFY_WEBHOOK", &url)]);
    let mut progress = Progress::default();
    let mut at = async |now: i64, orders_at: i64| {
        let fetch = tick(&job, orders_at, &mut progress, now).await;
        (fetch, notices(&root).len(), requests.try_iter().count())
    };
    let old = MARCH - 5 * HOUR;
    let nine = MARCH + 9 * HOUR;
    assert_eq!(
        at(MARCH - 20 * 24 * HOUR, old).await,
        (false, 0, 0),
        "new here"
    );
    assert_eq!(at(nine - MINUTE, old).await, (false, 0, 0), "too early");
    assert_eq!(at(nine, old).await, (true, 0, 0), "the orders come first");
    assert_eq!(at(nine + MINUTE, old).await, (false, 0, 0), "asked once");
    let fetched = nine + MINUTE;
    assert_eq!(at(nine + 2 * MINUTE, fetched).await, (false, 1, 1));
    assert_eq!(at(nine + 3 * MINUTE, fetched).await, (false, 1, 0));
    let later = nine + HOUR + 3 * MINUTE;
    assert_eq!(at(later, fetched).await, (false, 1, 1), "only what failed");
    assert_eq!(at(later + 2 * HOUR, fetched).await, (false, 1, 0));
    assert_eq!(notices(&root), ["2 月用车月报"]);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_report_waits_until_it_is_known_what_the_swaps_cost() {
    let root = temp("payments");
    let job = job(&root, &[]);
    let store = Store::open_data_dir(&root).unwrap();
    let swap = |number: &str| {
        serde_json::json!({
            "orderType": "pe_shaman_change", "orderNo": number, "vehicleId": "a",
            "priceCash": "127.89", "createTime": MARCH / 1000 - 3600, "orderStatus": "100",
            "orderStatusName": "已完成",
        })
    };
    let swaps = [swap("1"), swap("2")];
    store.record_orders_to_db("p", &swaps, MARCH).unwrap();
    let pay = |number: &str| {
        let payment = nio_store::swap_payments::SwapPayment {
            paid: 0.0,
            covered_by: Some("免费换电权益".into()),
            benefit: true,
        };
        store
            .save_payment("p", number, Some(payment), MARCH)
            .unwrap();
    };
    pay("1");
    let mut progress = Progress::default();
    let mut at = async |now: i64| {
        assert!(!tick(&job, i64::MAX, &mut progress, now).await);
        notices(&root).len()
    };
    let nine = MARCH + 9 * HOUR;
    assert_eq!(at(MARCH - 20 * 24 * HOUR).await, 0);
    assert_eq!(at(nine).await, 0);
    // An error page is no answer.
    store.save_payment_failed("p", "2", nine).unwrap();
    assert_eq!(at(nine + MINUTE).await, 0);
    pay("2");
    assert_eq!(at(nine + 2 * MINUTE).await, 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn the_quiet_hours_put_off_the_report_and_its_retries() {
    let root = temp("quiet");
    let (url, requests) = webhook();
    let quiet = ("NIO_ALERT_QUIET", "08:00-12:00");
    let job = job(&root, &[("NIO_NOTIFY_WEBHOOK", &url), quiet]);
    let mut progress = Progress::default();
    let mut at = async |hour: i64| {
        tick(&job, i64::MAX, &mut progress, MARCH + hour * HOUR).await;
        requests.try_iter().count()
    };
    assert_eq!(at(-24).await, 0);
    assert_eq!(at(9).await, 0);
    assert_eq!(at(12).await, 1, "refused");
    // The computer slept until the next morning.
    assert_eq!(at(24 + 9).await, 0);
    assert_eq!(at(24 + 12).await, 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn it_is_not_sent_when_turned_off_nor_later_on_when_turned_on_again() {
    let root = temp("off");
    let off = job(&root, &[("NIO_ALERT_OFF", "monthly")]);
    let on = job_without_settings(&off);
    let mut progress = Progress::default();
    tick(&off, i64::MAX, &mut progress, MARCH - 24 * HOUR).await;
    tick(&off, i64::MAX, &mut progress, MARCH + 10 * HOUR).await;
    tick(&on, i64::MAX, &mut progress, MARCH + 11 * HOUR).await;
    assert_eq!(notices(&root), Vec::<String>::new());
    std::fs::remove_dir_all(root).unwrap();
}

fn job_without_settings(job: &Job) -> Job {
    let mut other = job.clone();
    other.options.rules = Default::default();
    other
}
