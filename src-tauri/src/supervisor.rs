//! Supervises `nio-mated`, the local backend of the desktop shell.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const PREFERRED_PORT: u16 = 17659;

pub struct Supervisor {
    pub port: u16,
    pub web_dir: PathBuf,
    data_dir: PathBuf,
    mated_bin: PathBuf,
    mated: Mutex<Option<Child>>,
    quitting: AtomicBool,
}

fn free_port(preferred: u16) -> u16 {
    if let Ok(listener) = TcpListener::bind(("127.0.0.1", preferred)) {
        drop(listener);
        return preferred;
    }
    TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|l| l.local_addr().ok())
        .map(|addr| addr.port())
        .unwrap_or(preferred)
}

fn current_exe_ancestors() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(exe) = std::env::current_exe() else {
        return out;
    };
    let mut cur = exe.parent().map(Path::to_path_buf);
    while let Some(path) = cur {
        out.push(path.clone());
        cur = path.parent().map(Path::to_path_buf);
    }
    out
}

/// Resource directory layout in a bundled `.app`:
/// `Contents/Resources/app/web`, `Contents/Resources/bin/nio-mated`.
fn bundled_resources() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("NIO_DESKTOP_RESOURCES") {
        let path = PathBuf::from(raw);
        if path.is_dir() {
            return Some(path);
        }
    }
    for ancestor in current_exe_ancestors() {
        let resources = ancestor.join("Resources");
        if resources.join("app/web/index.html").is_file()
            || resources.join("bin/nio-mated").is_file()
        {
            return Some(resources);
        }
    }
    None
}

fn repo_root() -> Option<PathBuf> {
    current_exe_ancestors()
        .into_iter()
        .find(|ancestor| ancestor.join("crates/nio-mated/Cargo.toml").is_file())
}

fn resolve_web_dir() -> Result<PathBuf, String> {
    if let Ok(raw) = std::env::var("NIO_WEB_DIR") {
        let path = PathBuf::from(raw);
        if path.join("index.html").is_file() {
            return Ok(path);
        }
    }
    if let Some(resources) = bundled_resources() {
        let web = resources.join("app/web");
        if web.join("index.html").is_file() {
            return Ok(web);
        }
    }
    if let Some(repo) = repo_root() {
        for dir in [repo.join("dist"), repo.join("src-tauri/dist")] {
            if dir.join("index.html").is_file() {
                return Ok(dir);
            }
        }
    }
    Err("找不到桌面前端资源（dist/index.html），请先运行 npm run build 或使用打包后的 .app".into())
}

fn resolve_mated_bin() -> Result<PathBuf, String> {
    if let Ok(raw) = std::env::var("NIO_MATED_BIN") {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Some(resources) = bundled_resources() {
        let path = resources.join("bin/nio-mated");
        if path.is_file() {
            return Ok(path);
        }
    }
    if let Some(repo) = repo_root() {
        for profile in ["debug", "release"] {
            let path = repo.join("target").join(profile).join("nio-mated");
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    Err("找不到 nio-mated 可执行文件，请先运行 cargo build -p nio-mated".into())
}

fn pipe_logs<R: Read + Send + 'static>(reader: R, label: &'static str) {
    thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines().map_while(Result::ok) {
            if !line.trim().is_empty() {
                eprintln!("[{label}] {line}");
            }
        }
    });
}

fn wait_for_health(port: u16) -> bool {
    for _ in 0..150 {
        if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
            let request = format!(
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(request.as_bytes()).is_ok() {
                let mut buf = [0u8; 128];
                if let Ok(n) = stream.read(&mut buf) {
                    if String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200") {
                        return true;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

impl Supervisor {
    pub fn start(data_dir: &Path) -> Result<Arc<Self>, String> {
        fs::create_dir_all(data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
        let supervisor = Self {
            port: free_port(PREFERRED_PORT),
            web_dir: resolve_web_dir()?,
            data_dir: data_dir.to_path_buf(),
            mated_bin: resolve_mated_bin()?,
            mated: Mutex::new(None),
            quitting: AtomicBool::new(false),
        };
        let port = supervisor.port;
        *supervisor.mated.lock().unwrap() = Some(supervisor.spawn()?);
        if !wait_for_health(port) {
            // Dropping it ends the process.
            return Err(format!("nio-mated 未在端口 {port} 就绪"));
        }
        eprintln!(
            "[desktop] nio-mated ready on http://127.0.0.1:{port} (web={})",
            supervisor.web_dir.display()
        );
        Ok(Arc::new(supervisor))
    }

    fn spawn(&self) -> Result<Child, String> {
        let mut child = Command::new(&self.mated_bin)
            .env("NIO_PORT", self.port.to_string())
            .env("NIO_BIND_HOST", "127.0.0.1")
            .env("NIO_DATA_DIR", &self.data_dir)
            .env("NIO_KEYS_DIR", &self.data_dir)
            .env("NIO_ENV_FILE", self.data_dir.join("config.env"))
            .env("NIO_WEB_DIR", &self.web_dir)
            .env("NIO_APP_MODE", "desktop")
            .env(
                "NIO_DESKTOP_FINGERPRINT_SOCKET",
                crate::fingerprint::socket_path(&self.data_dir),
            )
            .env(
                "NIO_DESKTOP_NOTIFY_FILE",
                self.data_dir.join("desktop-notifications.json"),
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("启动 nio-mated 失败 ({}): {e}", self.mated_bin.display()))?;
        if let Some(out) = child.stdout.take() {
            pipe_logs(out, "nio-mated");
        }
        if let Some(err) = child.stderr.take() {
            pipe_logs(err, "nio-mated:err");
        }
        Ok(child)
    }

    /// Looks every `pause` whether `nio-mated` ended on its own and starts it again on the same
    /// port, which the windows keep using. After three starts in a row that did not last, calls
    /// `tell` once and tries less often.
    pub fn watch(self: &Arc<Self>, pause: Duration, tell: impl Fn() + Send + 'static) {
        let supervisor = self.clone();
        thread::spawn(move || {
            let long = pause * 30;
            let mut started = Instant::now();
            let mut failures = 0;
            loop {
                thread::sleep(if failures > 3 { long } else { pause });
                let mut mated = supervisor.mated.lock().unwrap();
                // Asked while holding the lock, so nothing is started after `stop`.
                if supervisor.quitting.load(Ordering::SeqCst) {
                    return;
                }
                let status = mated.as_mut().map(Child::try_wait);
                if matches!(status, Some(Ok(None))) {
                    if started.elapsed() > long {
                        failures = 0;
                    }
                    continue;
                }
                eprintln!("[desktop] nio-mated ended ({status:?}), starting it again");
                *mated = supervisor
                    .spawn()
                    .inspect_err(|err| eprintln!("[desktop] {err}"))
                    .ok();
                drop(mated);
                started = Instant::now();
                failures += 1;
                if failures == 4 {
                    tell();
                }
            }
        });
    }

    pub fn stop(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.mated.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in for `nio-mated` that ends at once until its start number `lasting`.
    fn supervisor(name: &str, lasting: usize) -> Arc<Supervisor> {
        let dir = std::env::temp_dir().join(format!("nio-watch-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mated_bin = dir.join("mated.sh");
        let script = format!(
            "#!/bin/sh\necho x >> \"$NIO_DATA_DIR/starts\"\n\
             [ $(wc -l < \"$NIO_DATA_DIR/starts\") -ge {lasting} ] && exec sleep 60\nexit 1\n"
        );
        fs::write(&mated_bin, script).unwrap();
        fs::set_permissions(&mated_bin, fs::Permissions::from_mode(0o700)).unwrap();
        Arc::new(Supervisor {
            port: 1,
            web_dir: dir.clone(),
            data_dir: dir,
            mated_bin,
            mated: Mutex::new(None),
            quitting: AtomicBool::new(false),
        })
    }

    #[test]
    fn a_dead_backend_is_started_again_and_the_owner_hears_when_that_does_not_help() {
        let check = |name: &str, lasting: usize, expected: (bool, usize, i32)| {
            let supervisor = supervisor(name, lasting);
            let told = Arc::new(Mutex::new(0));
            let count = told.clone();
            let tell = move || *count.lock().unwrap() += 1;
            supervisor.watch(Duration::from_millis(100), tell);
            // Running, number of starts, times the owner was told.
            let state = || {
                let mut mated = supervisor.mated.lock().unwrap();
                let status = mated.as_mut().map(Child::try_wait);
                let starts = fs::read_to_string(supervisor.data_dir.join("starts"));
                (
                    matches!(status, Some(Ok(None))),
                    starts.unwrap_or_default().lines().count(),
                    *told.lock().unwrap(),
                )
            };
            let began = Instant::now();
            while state() != expected && began.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(20));
            }
            thread::sleep(Duration::from_millis(300));
            assert_eq!(state(), expected, "{name}");
            supervisor.stop();
            thread::sleep(Duration::from_millis(300));
            assert!(!state().0, "stays off after quitting");
            fs::remove_dir_all(&supervisor.data_dir).unwrap();
        };
        check("once", 2, (true, 2, 0));
        check("never", 99, (false, 4, 1));
    }
}
