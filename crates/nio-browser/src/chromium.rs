//! Starts Chromium and exchanges DevTools messages with it over a pipe, so no debugging port is
//! opened.

use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PROFILE_PREFIX: &str = "nio-chromium-";

const COMMON_ARGS: &[&str] = &[
    "--remote-debugging-pipe",
    "--no-first-run",
    "--no-default-browser-check",
    "--no-service-autorun",
    "--password-store=basic",
    "--use-mock-keychain",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-default-apps",
    "--disable-extensions",
    "--disable-sync",
    "--disable-breakpad",
    "--disable-crash-reporter",
    "--disable-client-side-phishing-detection",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    "--disable-search-engine-choice-screen",
    "--disable-dev-shm-usage",
    "--metrics-recording-only",
    "--force-color-profile=srgb",
    "--lang=zh-CN",
];

/// Chromium in the image, or a browser installed on the Mac.
pub fn find_browser() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("NIO_CHROMIUM_PATH") {
        if !path.trim().is_empty() {
            return Some(PathBuf::from(path.trim()));
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut places = vec![
        PathBuf::from("/usr/bin/chromium"),
        PathBuf::from("/usr/bin/google-chrome"),
    ];
    for name in ["Google Chrome", "Chromium", "Microsoft Edge"] {
        let app = format!("Applications/{name}.app/Contents/MacOS/{name}");
        places.push(Path::new("/").join(&app));
        places.extend(home.as_ref().map(|home| home.join(&app)));
    }
    places.into_iter().find(|path| path.is_file())
}

fn pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Move both ends above the descriptors the browser uses and keep them out of its children.
    let mut moved = Vec::new();
    for fd in fds {
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let high = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
        if high < 0 {
            return Err(std::io::Error::last_os_error());
        }
        moved.push(unsafe { OwnedFd::from_raw_fd(high) });
    }
    let write = moved.pop().expect("two ends");
    let read = moved.pop().expect("two ends");
    Ok((read, write))
}

/// Profiles of helpers that were killed stay behind; the next one drops them.
fn remove_old_profiles(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let owner = name
            .strip_prefix(PROFILE_PREFIX)
            .and_then(|rest| rest.split('-').next()?.parse::<i32>().ok());
        // Signal 0 only asks whether the process exists.
        if owner.is_some_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } != 0) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

const LOG: &str = "nio-stderr.log";
pub const NO_SANDBOX: &str = "浏览器无法启用沙箱";

pub struct Chromium {
    child: Child,
    profile: PathBuf,
    input: File,
    messages: Receiver<Value>,
    next_id: u64,
}

impl Chromium {
    pub fn launch(program: &Path, args: &[&str]) -> Result<Self, String> {
        let dir = std::env::temp_dir();
        remove_old_profiles(&dir);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let profile = dir.join(format!("{PROFILE_PREFIX}{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&profile).map_err(|err| format!("无法创建浏览器目录: {err}"))?;
        let started = Self::start(program, args, &profile);
        if started.is_err() {
            let _ = std::fs::remove_dir_all(&profile);
        }
        started
    }

    fn start(program: &Path, args: &[&str], profile: &Path) -> Result<Self, String> {
        let failed = |err: std::io::Error| format!("无法启动浏览器: {err}");
        let (browser_reads, we_write) = pipe().map_err(failed)?;
        let (we_read, browser_writes) = pipe().map_err(failed)?;
        let (reads, writes) = (browser_reads.as_raw_fd(), browser_writes.as_raw_fd());
        let mut command = Command::new(program);
        command
            .args(COMMON_ARGS)
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(args)
            .arg("about:blank")
            .env("LANGUAGE", "zh-CN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(profile.join(LOG)).map_err(failed)?);
        // The DevTools pipe is fixed to descriptors 3 (commands) and 4 (replies).
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(reads, 3) < 0 || libc::dup2(writes, 4) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().map_err(failed)?;
        drop((browser_reads, browser_writes));

        let (sender, messages) = channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(File::from(we_read));
            let mut bytes = Vec::new();
            while matches!(reader.read_until(0, &mut bytes), Ok(n) if n > 0) {
                bytes.pop();
                if let Ok(message) = serde_json::from_slice(&bytes) {
                    if sender.send(message).is_err() {
                        break;
                    }
                }
                bytes.clear();
            }
        });
        Ok(Self {
            child,
            profile: profile.to_path_buf(),
            input: File::from(we_write),
            messages,
            next_id: 0,
        })
    }

    /// Sends a command without waiting for its reply.
    pub fn post(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<u64, String> {
        self.next_id += 1;
        let mut message = json!({"id": self.next_id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        let mut bytes = message.to_string().into_bytes();
        bytes.push(0);
        self.input
            .write_all(&bytes)
            .map_err(|_| "浏览器已退出".to_string())?;
        Ok(self.next_id)
    }

    /// The next message, or `None` at the deadline.
    pub fn next(&mut self, deadline: Instant) -> Result<Option<Value>, String> {
        let wait = deadline.saturating_duration_since(Instant::now());
        match self.messages.recv_timeout(wait) {
            Ok(message) => Ok(Some(message)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                let log = std::fs::read(self.profile.join(LOG)).unwrap_or_default();
                let no_sandbox = String::from_utf8_lossy(&log).contains("No usable sandbox");
                Err(if no_sandbox {
                    NO_SANDBOX.to_string()
                } else {
                    "浏览器已退出".to_string()
                })
            }
        }
    }
}

impl Drop for Chromium {
    fn drop(&mut self) {
        let _ = self.post(None, "Browser.close", json!({}));
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !matches!(self.child.try_wait(), Ok(Some(_)) | Err(_)) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.profile);
    }
}
