use nio_sidecar::*;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn runs_worker_and_returns_ipc_output() {
    let mut spec = SidecarSpec::new("/bin/sh");
    spec.args = vec![
        "-c".into(),
        "read line; printf '{\"type\":\"done\",\"line\":\"%s\"}\\n' \"$line\"".into(),
    ];
    let out = run_sidecar(&spec, Some("hello"), Arc::new(AtomicBool::new(false))).unwrap();
    assert_eq!(out.status, Some(0));
    assert!(!out.timed_out);
    let message = read_message_line(&out.stdout).unwrap();
    assert_eq!(message["type"], "done");
}

#[test]
fn timeout_kills_worker_group() {
    let mut spec = SidecarSpec::new("/bin/sh");
    spec.args = vec!["-c".into(), "sleep 30".into()];
    spec.timeout = Duration::from_millis(150);
    spec.term_grace = Duration::from_millis(200);
    let started = Instant::now();
    let out = run_sidecar(&spec, None, Arc::new(AtomicBool::new(false))).unwrap();
    assert!(out.timed_out);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn cancel_kills_background_children_in_group() {
    let dir = std::env::temp_dir().join(format!("nio-sidecar-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pid_file = dir.join("child.pid");
    let script = format!("sleep 30 & echo $! > {}; wait", pid_file.display());
    let mut spec = SidecarSpec::new("/bin/sh");
    spec.args = vec!["-c".into(), script];
    spec.term_grace = Duration::from_millis(200);
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let out = run_sidecar(&spec, None, cancel).unwrap();
    assert!(out.cancelled);
    let pid: i32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // ESRCH (-1) means the background child in the process group is gone.
    let alive = unsafe { libc::kill(pid, 0) } == 0;
    assert!(!alive, "background child {pid} survived group kill");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cleans_up_worker_display_files() {
    let dir = std::env::temp_dir().join(format!("nio-display-{}", std::process::id()));
    std::fs::create_dir_all(dir.join(".X11-unix")).unwrap();
    let (lock, socket) = display_paths(&dir, 99);
    std::fs::write(&lock, "123").unwrap();
    std::fs::write(&socket, "").unwrap();
    cleanup_display(&dir, 99);
    assert!(!lock.exists());
    assert!(!socket.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn streams_ready_line_before_worker_exits() {
    let mut spec = SidecarSpec::new("/bin/sh");
    spec.args = vec![
        "-c".into(),
        "printf '{\"type\":\"ready\"}\\n'; sleep 0.2; printf '{\"type\":\"done\",\"result\":null}\\n'".into(),
    ];
    let (tx, rx) = std::sync::mpsc::channel();
    let out = run_sidecar_with_lines(
        &spec,
        None,
        Arc::new(AtomicBool::new(false)),
        move |line| {
            if line.contains("\"ready\"") {
                let _ = tx.send(());
            }
        },
    )
    .unwrap();
    assert_eq!(out.status, Some(0));
    assert!(rx.try_recv().is_ok());
    assert_eq!(read_message_line(&out.stdout).unwrap()["type"], "done");
}
