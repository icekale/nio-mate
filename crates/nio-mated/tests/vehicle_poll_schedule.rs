//! Runs the real scheduler against a local proxy that drops every connection.
//! Kept in its own test binary because it sets process-wide proxy variables.

use nio_api::WorkspaceHandler;
use nio_mated::workspace::DaemonWorkspace;
use nio_mated::DaemonConfig;
use serde_json::Value;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn failed_poll_waits_a_full_interval_and_is_visible_in_the_log() {
    let hosts = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = std::net::TcpListener::bind(("localhost", 0)).unwrap();
    let proxy = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    let seen = hosts.clone();
    std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let mut buf = [0u8; 512];
            let n = socket.read(&mut buf).unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n]);
            seen.lock()
                .unwrap()
                .push(line.lines().next().unwrap_or("").to_string());
        }
    });
    std::env::set_var("HTTPS_PROXY", &proxy);

    let root = std::env::temp_dir().join(format!("nio-sched-{}", nio_auth::random_uuid()));
    let vectors: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join("session")
                .join("vectors.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let mut account: nio_auth::SavedAccount =
        serde_json::from_value(vectors["shapes"]["savedAccount"].clone()).unwrap();
    account.login.expires_at = None;
    let login = account.login.clone();
    let profile_dir = root.join("data").join("profiles").join(&login.profile);
    std::fs::create_dir_all(&profile_dir).unwrap();
    std::fs::write(
        root.join("data/settings.env"),
        "NIO_DRIVE_TRACKING=0\nNIO_VEHICLE_POLL_DAY_SEC=1234\nNIO_VEHICLE_POLL_NIGHT_SEC=1234\n",
    )
    .unwrap();
    let config = DaemonConfig {
        port: 0,
        data_dir: root.join("data"),
        keys_dir: root.join("keys"),
        web_dir: root.join("web"),
        web_password: String::new(),
        profile: login.profile.clone(),
        vehicle_id: "default".into(),
        brand: Default::default(),
        login_gateway: nio_mated::login::GATEWAY.into(),
    };
    let state = nio_api::build_state(
        nio_api::SessionCore::memory(Some(account)),
        "",
        Arc::new(nio_api::NoWorkspace),
        root.join("web"),
        root.join("data").join("data"),
    );
    let log_dir = nio_mated::vehicle_extra::resolve_extra_data_dir(
        &root.join("data").join("data"),
        &login.profile,
        login.vehicle_id.as_deref(),
    );
    let vehicle_errors = || {
        nio_mated::fetch_log::read_logs(&log_dir)
            .into_iter()
            .filter(|e| e["slot"] == "vehicle" && e["level"] == "error")
            .collect::<Vec<_>>()
    };
    let vehicle_requests = || {
        let hosts = hosts.lock().unwrap();
        hosts
            .iter()
            .filter(|line| line.contains("icar.nio.com"))
            .count()
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let scheduler = tokio::spawn(nio_mated::fetch::run_scheduler(
        config,
        state,
        cancel.clone(),
    ));
    for _ in 0..200 {
        if !vehicle_errors().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let requests_after_first_poll = vehicle_requests();
    assert!(
        requests_after_first_poll > 0,
        "the poll must have been attempted"
    );
    tokio::time::sleep(Duration::from_secs(4)).await;

    assert_eq!(
        vehicle_requests(),
        requests_after_first_poll,
        "a failed poll must not be retried before the interval elapses"
    );
    let errors = vehicle_errors();
    assert_eq!(errors.len(), 1);
    assert!(errors[0]["message"]
        .as_str()
        .unwrap()
        .starts_with("拉取失败："));
    let error = errors[0].to_string();
    assert!(error.contains("连不上 icar.nio.com，") || error.contains("连不上 app.nio.com，"));
    assert!(error.contains("请稍后重试或检查网络连接"), "{error}");
    assert!(
        !error.contains("://") && !error.contains("/api/") && !error.contains("sign="),
        "no request URL in errors"
    );

    let flags = nio_mated::workspace::triggers();
    let vehicle = flags.vehicle_schedule.lock().unwrap().clone();
    assert_eq!(
        vehicle.interval_sec,
        Some(1234),
        "the interval in the settings applies"
    );
    let wait = vehicle.next_at.unwrap() - nio_mated::persist::current_timestamp();
    assert!(
        (1_200_000..1_234_000).contains(&wait),
        "next run in {wait}ms"
    );
    assert!(flags.change_schedule.lock().unwrap().next_at.is_some());
    assert!(flags.checkin_schedule.lock().unwrap().next_at.is_some());

    // Asking for a refresh does not wait for the next look of the resting scheduler.
    let ws = DaemonWorkspace::new_with_data_dir(
        Arc::new(nio_api::StoreWorkspace::new(
            nio_store::Store::open_data_dir(&root.join("data").join("data")).unwrap(),
            "p",
            "v",
        )),
        root.join("data/settings.env"),
        root.join("card-layout.json"),
        root.join("data").join("data"),
    );
    for _ in 0..2 {
        let before = vehicle_errors().len();
        let asked = std::time::Instant::now();
        let request = nio_api::WorkspaceRequest {
            method: "POST".into(),
            path: "/trigger/vehicle".into(),
            query: String::new(),
            headers: vec![],
            body: vec![],
            scope: None,
        };
        assert_eq!(ws.serve(request).await.status, 200);
        while vehicle_errors().len() == before {
            assert!(
                asked.elapsed() < Duration::from_secs(3),
                "a refresh starts at once"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    cancel.store(true, Ordering::Relaxed);
    let _ = tokio::time::timeout(Duration::from_secs(3), scheduler).await;
    let _ = std::fs::remove_dir_all(&root);
}
