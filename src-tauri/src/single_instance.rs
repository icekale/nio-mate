//! Single-instance guard: the second launch connects to the first instance's Unix socket and
//! asks it to reveal the main window, then exits.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub fn socket_path(data_dir: &Path) -> PathBuf {
    data_dir.join("instance.sock")
}

/// Returns `Ok(None)` when another instance is already running (and has been notified).
pub fn try_acquire(data_dir: &Path) -> Result<Option<UnixListener>, String> {
    let path = socket_path(data_dir);
    if let Ok(mut stream) = UnixStream::connect(&path) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.write_all(b"show\n");
        return Ok(None);
    }
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let listener = UnixListener::bind(&path).map_err(|e| format!("无法创建单实例锁: {e}"))?;
    Ok(Some(listener))
}

pub fn listen(listener: UnixListener, on_show: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 32];
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let command = stream
                .read(&mut buf)
                .map(|n| String::from_utf8_lossy(&buf[..n]).trim().to_string())
                .unwrap_or_default();
            if command == "show" {
                on_show();
            }
        }
    });
}
