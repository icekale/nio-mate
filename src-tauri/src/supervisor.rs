//! Supervises the two local backend processes used by the desktop shell:
//! `nio-mated` (Rust HTTP server + scheduler) and the optional Node sidecar
//! (protocol login, check-in/welfare/stock/order side features, extra APIs).

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub const PREFERRED_PORT: u16 = 17659;
pub const PREFERRED_SIDECAR_PORT: u16 = 17862;

pub struct Supervisor {
    pub port: u16,
    pub sidecar_port: Option<u16>,
    pub web_dir: PathBuf,
    pub mated_bin: PathBuf,
    pub node_bin: Option<PathBuf>,
    mated: Mutex<Option<Child>>,
    sidecar: Mutex<Option<Child>>,
    quitting: Arc<AtomicBool>,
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

fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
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
/// `Contents/Resources/app/web`, `Contents/Resources/app/{sidecar,protocol-login}.cjs`,
/// `Contents/Resources/bin/{nio-mated,node}`.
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
    for ancestor in current_exe_ancestors() {
        if ancestor.join("crates/nio-mated/Cargo.toml").is_file() {
            return Some(ancestor);
        }
    }
    None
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

fn resolve_node_bin() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("NIO_NODE_BIN") {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(resources) = bundled_resources() {
        let path = resources.join("bin/node");
        if path.is_file() {
            return Some(path);
        }
    }
    find_in_path("node").or_else(|| {
        ["/opt/homebrew/bin/node", "/usr/local/bin/node"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
    })
}

fn resolve_sidecar_script() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("NIO_SIDECAR_SCRIPT") {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(resources) = bundled_resources() {
        let path = resources.join("app/sidecar.cjs");
        if path.is_file() {
            return Some(path);
        }
    }
    repo_root()
        .map(|repo| repo.join("src-tauri/resources/sidecar.cjs"))
        .filter(|p| p.is_file())
}

fn resolve_login_script() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("NIO_LOGIN_SCRIPT") {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(resources) = bundled_resources() {
        let path = resources.join("app/protocol-login.cjs");
        if path.is_file() {
            return Some(path);
        }
    }
    repo_root()
        .map(|repo| repo.join("src-tauri/resources/protocol-login.cjs"))
        .filter(|p| p.is_file())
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
        let web_dir = resolve_web_dir()?;
        let mated_bin = resolve_mated_bin()?;
        let node_bin = resolve_node_bin();
        let sidecar_script = resolve_sidecar_script();
        let login_script = resolve_login_script();
        let port = free_port(PREFERRED_PORT);
        let sidecar_port = sidecar_script
            .as_ref()
            .filter(|_| node_bin.is_some())
            .map(|_| free_port(PREFERRED_SIDECAR_PORT));
        let env_file = data_dir.join("config.env");
        let quitting = Arc::new(AtomicBool::new(false));

        let mut sidecar_child = None;
        if let (Some(node), Some(script), Some(sp)) =
            (node_bin.as_ref(), sidecar_script.as_ref(), sidecar_port)
        {
            let mut cmd = Command::new(node);
            cmd.arg(script)
                .env("NIO_DATA_DIR", data_dir)
                .env("NIO_KEYS_DIR", data_dir)
                .env("NIO_SIDECAR_PORT", sp.to_string())
                .env("NIO_SIDECAR_ENV_FILE", &env_file)
                .env("NIO_WEB_DIR", &web_dir)
                .env("NIO_APP_MODE", "desktop")
                .env(
                    "NIO_DESKTOP_NOTIFY_FILE",
                    data_dir.join("desktop-notifications.json"),
                )
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            match cmd.spawn() {
                Ok(mut child) => {
                    if let Some(out) = child.stdout.take() {
                        pipe_logs(out, "sidecar");
                    }
                    if let Some(err) = child.stderr.take() {
                        pipe_logs(err, "sidecar:err");
                    }
                    sidecar_child = Some(child);
                }
                Err(err) => eprintln!("[desktop] 启动 Node sidecar 失败: {err}"),
            }
        }

        let mut cmd = Command::new(&mated_bin);
        cmd.env("NIO_PORT", port.to_string())
            .env("NIO_BIND_HOST", "127.0.0.1")
            .env("NIO_DATA_DIR", data_dir)
            .env("NIO_KEYS_DIR", data_dir)
            .env("NIO_ENV_FILE", &env_file)
            .env("NIO_WEB_DIR", &web_dir)
            .env("NIO_SIDECAR_RUNTIME_DIR", std::env::temp_dir())
            .env("NIO_APP_MODE", "desktop")
            .env("NIO_DESKTOP_RENEW", "1")
            .env(
                "NIO_DESKTOP_NOTIFY_FILE",
                data_dir.join("desktop-notifications.json"),
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(sp) = sidecar_port {
            cmd.env("NIO_SIDECAR_HTTP_URL", format!("http://127.0.0.1:{sp}"));
        }
        if let Some(script) = login_script.as_ref() {
            cmd.env("NIO_LOGIN_SCRIPT", script);
        }
        if let Some(node) = node_bin.as_ref() {
            cmd.env("NIO_SIDECAR_PROGRAM", node);
        }
        let mut mated_child = cmd
            .spawn()
            .map_err(|e| format!("启动 nio-mated 失败 ({}): {e}", mated_bin.display()))?;
        if let Some(out) = mated_child.stdout.take() {
            pipe_logs(out, "nio-mated");
        }
        if let Some(err) = mated_child.stderr.take() {
            pipe_logs(err, "nio-mated:err");
        }

        if !wait_for_health(port) {
            let _ = mated_child.kill();
            let _ = mated_child.wait();
            if let Some(mut child) = sidecar_child {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(format!("nio-mated 未在端口 {port} 就绪"));
        }
        eprintln!(
            "[desktop] nio-mated ready on http://127.0.0.1:{port} (sidecar={:?}, web={})",
            sidecar_port,
            web_dir.display()
        );

        Ok(Arc::new(Self {
            port,
            sidecar_port,
            web_dir,
            mated_bin,
            node_bin,
            mated: Mutex::new(Some(mated_child)),
            sidecar: Mutex::new(sidecar_child),
            quitting,
        }))
    }

    pub fn stop(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        if let Some(mut child) = self.sidecar.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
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
