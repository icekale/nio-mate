use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct SidecarSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub timeout: Duration,
    pub term_grace: Duration,
    /// X display owned by this worker (e.g. 99); cleaned up after exit.
    pub display: Option<u32>,
    /// Directory holding X11 sockets/locks; production uses `/tmp`.
    pub runtime_dir: PathBuf,
}

impl SidecarSpec {
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
            timeout: Duration::from_secs(60),
            term_grace: Duration::from_secs(4),
            display: None,
            runtime_dir: PathBuf::from("/tmp"),
        }
    }

    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn display(mut self, display: u32, runtime_dir: impl Into<PathBuf>) -> Self {
        self.display = Some(display);
        self.runtime_dir = runtime_dir.into();
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidecarOutput {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
}

pub fn display_paths(runtime_dir: &Path, display: u32) -> (PathBuf, PathBuf) {
    (
        runtime_dir.join(format!(".X{display}-lock")),
        runtime_dir.join(format!(".X11-unix/X{display}")),
    )
}

/// Removes stale X11 lock/socket files for a display owned by a finished worker.
pub fn cleanup_display(runtime_dir: &Path, display: u32) {
    let (lock, socket) = display_paths(runtime_dir, display);
    let _ = fs::remove_file(lock);
    let _ = fs::remove_file(socket);
}

fn kill_group(pid: u32, signal: i32) {
    // Negative pid targets the whole process group created by process_group(0).
    unsafe {
        libc::kill(-(pid as i32), signal);
    }
}

fn read_all(mut reader: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).to_string()
    })
}

fn read_lines(
    mut reader: impl Read + Send + 'static,
    mut on_line: impl FnMut(&str) + Send + 'static,
) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(&mut reader);
        let mut text = String::new();
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match reader.read_until(b'\n', &mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&bytes);
                    text.push_str(&line);
                    on_line(line.trim());
                }
            }
        }
        text
    })
}

/// Runs a sidecar in its own process group. On normal exit, timeout or cancel the whole
/// group is terminated (SIGTERM, then SIGKILL after `term_grace`) so no Chromium/Xvfb
/// orphans survive, and the worker display is cleaned up.
pub fn run_sidecar(
    spec: &SidecarSpec,
    input: Option<&str>,
    cancel: Arc<AtomicBool>,
) -> Result<SidecarOutput, String> {
    run_sidecar_with_lines(spec, input, cancel, |_| {})
}

/// Like `run_sidecar`, but invokes `on_line` for each stdout line as it arrives.
pub fn run_sidecar_with_lines(
    spec: &SidecarSpec,
    input: Option<&str>,
    cancel: Arc<AtomicBool>,
    on_line: impl FnMut(&str) + Send + 'static,
) -> Result<SidecarOutput, String> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    if let Some(input) = input {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
            let _ = stdin.write_all(b"\n");
        }
    } else {
        drop(child.stdin.take());
    }
    let stdout = read_lines(child.stdout.take().expect("stdout piped"), on_line);
    let stderr = read_all(child.stderr.take().expect("stderr piped"));

    let started = Instant::now();
    let mut timed_out = false;
    let mut cancelled = false;
    let mut status = None;
    let mut term_sent_at: Option<Instant> = None;
    let mut kill_sent = false;
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                status = exit.code();
                break;
            }
            Ok(None) => {}
            Err(err) => return Err(err.to_string()),
        }
        let now = Instant::now();
        if term_sent_at.is_none() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                kill_group(pid, libc::SIGTERM);
                term_sent_at = Some(now);
            } else if now.duration_since(started) >= spec.timeout {
                timed_out = true;
                kill_group(pid, libc::SIGTERM);
                term_sent_at = Some(now);
            }
        } else if let Some(sent) = term_sent_at {
            if !kill_sent && now.duration_since(sent) >= spec.term_grace {
                kill_group(pid, libc::SIGKILL);
                kill_sent = true;
            } else if now.duration_since(sent) >= spec.term_grace + Duration::from_secs(2) {
                break;
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    // Always reap any background children left in the worker group.
    kill_group(pid, libc::SIGTERM);
    if let Some(display) = spec.display {
        cleanup_display(&spec.runtime_dir, display);
    }
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    Ok(SidecarOutput {
        status,
        stdout,
        stderr,
        timed_out,
        cancelled,
    })
}

/// Parses one JSON IPC line (`{"type":"done","result":...}` etc.).
pub fn read_message_line(stdout: &str) -> Option<serde_json::Value> {
    stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<serde_json::Value>(line.trim()).ok())
}
