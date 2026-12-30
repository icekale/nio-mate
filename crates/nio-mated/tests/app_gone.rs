use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The Mac app can be killed without a chance to stop its service.
#[test]
fn the_service_ends_with_the_app_that_started_it() {
    let root = std::env::temp_dir().join(format!("nio-app-gone-{}", nio_auth::random_uuid()));
    std::fs::create_dir_all(&root).unwrap();
    let mut app = Command::new("/bin/sh")
        .args(["-c", "\"$0\" >/dev/null 2>&1 & echo $!; wait"])
        .arg(env!("CARGO_BIN_EXE_nio-mated"))
        .env("NIO_APP_MODE", "desktop")
        .env("NIO_FETCH_ENABLED", "0")
        .env("NIO_BIND_HOST", "127.0.0.1")
        .env("NIO_PORT", "0")
        .env("NIO_DATA_DIR", &root)
        .env("NIO_KEYS_DIR", &root)
        .env("NIO_WEB_DIR", &root)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut service = String::new();
    let mut out = BufReader::new(app.stdout.take().unwrap());
    out.read_line(&mut service).unwrap();
    let runs = || {
        let found = Command::new("kill").args(["-0", service.trim()]).output();
        found.unwrap().status.success()
    };
    std::thread::sleep(Duration::from_secs(3));
    assert!(runs(), "stays while the app is there");
    app.kill().unwrap();
    app.wait().unwrap();
    let began = Instant::now();
    while runs() && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let left = runs();
    let _ = Command::new("kill").arg(service.trim()).output();
    std::fs::remove_dir_all(&root).unwrap();
    assert!(!left, "still running after the app was killed");
}
