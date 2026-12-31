use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The app has no other file for its backend: without this there are no records and no pages.
#[test]
fn the_app_is_its_own_backend() {
    let dir = std::env::temp_dir().join(format!("nio-serve-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let free = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let mut backend = Command::new(env!("CARGO_BIN_EXE_nio-mate-desktop"))
        .arg("--serve")
        .env("NIO_PORT", port.to_string())
        .env("NIO_BIND_HOST", "127.0.0.1")
        .env("NIO_DATA_DIR", &dir)
        .env("NIO_KEYS_DIR", &dir)
        .env("NIO_ENV_FILE", dir.join("config.env"))
        .env("NIO_WEB_DIR", &dir)
        .env("NIO_APP_MODE", "desktop")
        // Only this Mac can ask, so nobody has to sign in, whatever is set.
        .env("NIO_WEB_PASSWORD", "only for Docker")
        .env("NIO_FETCH_ENABLED", "0")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let session = || -> std::io::Result<String> {
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        write!(
            stream,
            "GET /api/session HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer)
    };
    let began = Instant::now();
    let mut answer = session();
    while answer.is_err() && began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(50));
        answer = session();
    }
    backend.kill().unwrap();
    backend.wait().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(answer.unwrap().starts_with("HTTP/1.1 200"));
}
