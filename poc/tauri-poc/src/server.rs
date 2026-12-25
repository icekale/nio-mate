//! Tiny loopback HTTP server (std::net::TcpListener) serving the control UI, synthetic login
//! test pages, and a small API. Binds 127.0.0.1:17659 by default and falls back to an
//! OS-assigned port when 17659 is busy (or when POC_FORCE_PORT_FALLBACK=1).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PREFERRED_PORT: u16 = 17659;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestEntry {
    pub seq: usize,
    pub method: String,
    pub path: String,
    pub host: String,
    pub origin: Option<String>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
    pub status: u16,
}

#[derive(Clone)]
pub struct ServerHandle {
    pub port: u16,
    pub preferred_port: u16,
    pub used_preferred: bool,
    pub origin: String,
    pub log: Arc<Mutex<Vec<RequestEntry>>>,
    pub count: Arc<AtomicUsize>,
    pub stop: Arc<AtomicBool>,
}

impl ServerHandle {
    pub fn requests(&self) -> Vec<RequestEntry> {
        self.log.lock().unwrap().clone()
    }

    pub fn recent(&self, n: usize) -> Vec<RequestEntry> {
        let l = self.log.lock().unwrap();
        let start = l.len().saturating_sub(n);
        l[start..].to_vec()
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// Find the first request whose path (without query) equals `path`.
    pub fn find_request(&self, path: &str) -> Option<RequestEntry> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .find(|e| e.path.split('?').next() == Some(path))
            .cloned()
    }


    pub fn info(&self) -> serde_json::Value {
        json!({
            "port": self.port,
            "preferred_port": self.preferred_port,
            "used_preferred": self.used_preferred,
            "origin": self.origin,
            "request_count": self.count(),
        })
    }
}

pub fn start(preferred: u16, force_fallback: bool) -> std::io::Result<ServerHandle> {
    let listener = if force_fallback {
        TcpListener::bind(("127.0.0.1", 0))?
    } else {
        match TcpListener::bind(("127.0.0.1", preferred)) {
            Ok(l) => l,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => TcpListener::bind(("127.0.0.1", 0))?,
            Err(e) => return Err(e),
        }
    };
    let port = listener.local_addr()?.port();
    let used_preferred = !force_fallback && port == preferred;
    let handle = ServerHandle {
        port,
        preferred_port: preferred,
        used_preferred,
        origin: format!("http://127.0.0.1:{port}"),
        log: Arc::new(Mutex::new(Vec::new())),
        count: Arc::new(AtomicUsize::new(0)),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let h = handle.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            if h.stop.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(s) = stream {
                let h2 = h.clone();
                thread::spawn(move || {
                    let _ = handle_connection(s, h2);
                });
            }
        }
    });
    Ok(handle)
}

struct Response {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn new(status: u16, reason: &'static str, content_type: &str, body: impl Into<Vec<u8>>) -> Self {
        Response {
            status,
            reason,
            headers: vec![("Content-Type".into(), content_type.into())],
            body: body.into(),
        }
    }

    fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }

    fn html(body: impl Into<String>) -> Self {
        Response::new(200, "OK", "text/html; charset=utf-8", body.into().into_bytes())
    }

    fn json(v: serde_json::Value) -> Self {
        Response::new(200, "OK", "application/json; charset=utf-8", v.to_string().into_bytes())
    }

    fn redirect(location: &str) -> Self {
        Response::new(302, "Found", "text/plain; charset=utf-8", Vec::new()).header("Location", location)
    }
}

fn handle_connection(mut stream: TcpStream, server: ServerHandle) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 2048];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 65_536 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if buf.is_empty() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/").to_string();
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let path_only = target.split('?').next().unwrap_or("/").to_string();
    let resp = route(&method, &target, &headers, &server);

    let seq = server.count.fetch_add(1, Ordering::SeqCst) + 1;
    server.log.lock().unwrap().push(RequestEntry {
        seq,
        method: method.clone(),
        path: target.clone(),
        host: headers.get("host").cloned().unwrap_or_default(),
        origin: headers.get("origin").cloned(),
        cookie: headers.get("cookie").cloned(),
        user_agent: headers.get("user-agent").cloned(),
        status: resp.status,
    });
    let _ = path_only;

    let mut out = Vec::with_capacity(256 + resp.body.len());
    out.extend_from_slice(format!("HTTP/1.1 {} {}\r\n", resp.status, resp.reason).as_bytes());
    out.extend_from_slice(format!("Content-Length: {}\r\n", resp.body.len()).as_bytes());
    out.extend_from_slice(b"Cache-Control: no-store\r\n");
    out.extend_from_slice(b"Connection: close\r\n");
    for (k, v) in &resp.headers {
        out.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&resp.body);
    stream.write_all(&out)?;
    stream.flush()?;
    Ok(())
}

fn route(method: &str, target: &str, headers: &HashMap<String, String>, server: &ServerHandle) -> Response {
    if method != "GET" {
        return Response::new(405, "Method Not Allowed", "application/json", json!({"ok": false, "error": "method_not_allowed"}).to_string().into_bytes());
    }
    let path = target.split('?').next().unwrap_or("/");
    match path {
        "/" => Response::html(CONTROL_UI_HTML.replace("{{PORT}}", &server.port.to_string())),
        "/panel.html" => Response::html(PANEL_HTML),
        "/api/panel" => Response::json(json!({
            "ok": true,
            "title": "NIO Mate",
            "status": "ready",
            "loggedIn": false,
            "rows": [
                { "label": "账号", "value": "未登录" },
                { "label": "车辆", "value": "未选择" },
                { "label": "续航", "value": "— km" },
                { "label": "轮询", "value": "day · 30 分钟" },
            ],
            "origin": server.origin,
            "port": server.port,
            "note": "POC synthetic panel data (no NIO account)",
            "server_time_ms": crate::util::now_ms(),
        })),
        "/api/ping" => Response::json(json!({
            "ok": true,
            "pong": true,
            "port": server.port,
            "host_header": headers.get("host").cloned().unwrap_or_default(),
            "origin_header": headers.get("origin").cloned(),
            "server_time_ms": crate::util::now_ms(),
        })),
        "/api/echo-cookie" => Response::json(json!({
            "ok": true,
            "cookie": headers.get("cookie").cloned().unwrap_or_default(),
            "user_agent": headers.get("user-agent").cloned().unwrap_or_default(),
        })),
        "/login-set" => Response::html(LOGIN_SET_HTML)
            .header("Set-Cookie", "poc_http_cookie=http-only-value; Path=/; HttpOnly; Max-Age=86400; SameSite=Lax")
            .header("Set-Cookie", "poc_secure_cookie=secure-value; Path=/; Secure; Max-Age=86400; SameSite=Strict")
            .header("Set-Cookie", "poc_session_cookie=session-value; Path=/; HttpOnly"),
        "/login-plain" => Response::html(LOGIN_PLAIN_HTML),
        "/persist-set" => Response::html(PERSIST_SET_HTML)
            .header("Set-Cookie", "poc_persist_cookie=persist-value-1; Path=/; HttpOnly; Max-Age=2592000; SameSite=Lax"),
        "/set-store-a" => Response::html(STORE_A_HTML)
            .header("Set-Cookie", "poc_store_a=value-a-1; Path=/; HttpOnly; Max-Age=86400; SameSite=Lax")
            .header("Set-Cookie", "poc_store_a2=value-a-2; Path=/; Max-Age=86400; SameSite=Lax"),
        "/set-store-b" => Response::html(STORE_B_HTML)
            .header("Set-Cookie", "poc_store_b=value-b-1; Path=/; HttpOnly; Max-Age=86400; SameSite=Lax")
            .header("Set-Cookie", "poc_store_b2=value-b-2; Path=/; Max-Age=86400; SameSite=Lax"),
        "/read-storage" => Response::html(READ_STORAGE_HTML),
        "/blocked" => Response::html("<!doctype html><html><head><title>poc-blocked-page</title></head><body><h1>BLOCKED TARGET LOADED</h1></body></html>"),
        "/redirect-evil" => Response::redirect("https://evil.com/"),
        "/redirect-local" => Response::redirect("/login-plain"),
        "/download" => Response::new(200, "OK", "text/plain; charset=utf-8", "poc download body\n".as_bytes().to_vec())
            .header("Content-Disposition", "attachment; filename=\"poc-download.txt\""),
        "/favicon.ico" => Response::new(204, "No Content", "image/x-icon", Vec::new()),
        _ => Response::new(404, "Not Found", "application/json; charset=utf-8", json!({"ok": false, "error": "not_found", "path": path}).to_string().into_bytes()),
    }
}

const CONTROL_UI_HTML: &str = include_str!("control_ui.html");
const PANEL_HTML: &str = include_str!("panel.html");

const LOGIN_SET_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-login-set</title></head>
<body>
<h1>POC synthetic login page (JS cookie + HttpOnly Set-Cookie)</h1>
<pre id="out">pending</pre>
<script>
  document.cookie = "poc_js_cookie=js-value-1; Path=/; Max-Age=86400; SameSite=Lax";
  document.getElementById('out').textContent = JSON.stringify({
    title: document.title,
    documentCookie: document.cookie,
    origin: location.origin
  });
</script>
</body></html>
"#;

const LOGIN_PLAIN_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-login-plain</title></head>
<body><h1>POC synthetic login page</h1><p id="info">plain</p></body></html>
"#;

const PERSIST_SET_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-persist-set</title></head>
<body>
<h1>POC persistent cookie page</h1>
<script>
  document.cookie = "poc_persist_js=persist-js-1; Path=/; Max-Age=2592000";
  document.title = 'poc-persist-set';
</script>
</body></html>
"#;

const STORE_A_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-set-store-a</title></head>
<body>
<h1>POC store A marker page</h1>
<script>
  localStorage.setItem('poc_ls', 'store-a-ls');
  document.cookie = "poc_store_a_js=js-a; Path=/; Max-Age=86400";
  window.__pocMarkers = { idb: false, cache: false, idbError: null, cacheError: null };
  try {
    const req = indexedDB.open('poc_idb', 1);
    req.onupgradeneeded = () => { req.result.createObjectStore('kv'); };
    req.onsuccess = () => {
      const db = req.result;
      const tx = db.transaction('kv', 'readwrite');
      tx.objectStore('kv').put('store-a-idb', 'k');
      tx.oncomplete = () => { window.__pocMarkers.idb = true; db.close(); };
      tx.onerror = () => { window.__pocMarkers.idbError = String(tx.error); };
    };
    req.onerror = () => { window.__pocMarkers.idbError = String(req.error); };
  } catch (e) { window.__pocMarkers.idbError = String(e); }
  try {
    caches.open('poc_cache_a')
      .then((c) => c.put('/poc-cache-item-a', new Response('cache-a', { headers: { 'Content-Type': 'text/plain' } })))
      .then(() => { window.__pocMarkers.cache = true; })
      .catch((e) => { window.__pocMarkers.cacheError = String(e); });
  } catch (e) { window.__pocMarkers.cacheError = String(e); }
  document.title = 'poc-set-store-a';
</script>
</body></html>
"#;

const STORE_B_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-set-store-b</title></head>
<body>
<h1>POC store B marker page</h1>
<script>
  localStorage.setItem('poc_ls', 'store-b-ls');
  document.cookie = "poc_store_b_js=js-b; Path=/; Max-Age=86400";
  window.__pocMarkers = { idb: false, cache: false, idbError: null, cacheError: null };
  try {
    const req = indexedDB.open('poc_idb', 1);
    req.onupgradeneeded = () => { req.result.createObjectStore('kv'); };
    req.onsuccess = () => {
      const db = req.result;
      const tx = db.transaction('kv', 'readwrite');
      tx.objectStore('kv').put('store-b-idb', 'k');
      tx.oncomplete = () => { window.__pocMarkers.idb = true; db.close(); };
      tx.onerror = () => { window.__pocMarkers.idbError = String(tx.error); };
    };
    req.onerror = () => { window.__pocMarkers.idbError = String(req.error); };
  } catch (e) { window.__pocMarkers.idbError = String(e); }
  try {
    caches.open('poc_cache_b')
      .then((c) => c.put('/poc-cache-item-b', new Response('cache-b', { headers: { 'Content-Type': 'text/plain' } })))
      .then(() => { window.__pocMarkers.cache = true; })
      .catch((e) => { window.__pocMarkers.cacheError = String(e); });
  } catch (e) { window.__pocMarkers.cacheError = String(e); }
  document.title = 'poc-set-store-b';
</script>
</body></html>
"#;

const READ_STORAGE_HTML: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>poc-read-storage</title></head>
<body>
<h1>POC storage readback</h1>
<pre id="out">pending</pre>
<script>
  (async () => {
    const out = {
      ls: localStorage.getItem('poc_ls'),
      cookie: document.cookie,
      idbDatabases: null,
      idb: null,
      idbError: null,
      cacheKeys: null,
      cacheError: null
    };
    try {
      if (indexedDB.databases) {
        out.idbDatabases = (await indexedDB.databases()).map((d) => d.name);
      }
      if (out.idbDatabases && out.idbDatabases.includes('poc_idb')) {
        out.idb = await new Promise((resolve) => {
          const req = indexedDB.open('poc_idb');
          req.onerror = () => resolve('error:' + String(req.error));
          req.onsuccess = () => {
            const db = req.result;
            if (!db.objectStoreNames.contains('kv')) { db.close(); resolve(null); return; }
            const get = db.transaction('kv', 'readonly').objectStore('kv').get('k');
            get.onsuccess = () => { db.close(); resolve(get.result === undefined ? null : get.result); };
            get.onerror = () => { db.close(); resolve('error:' + String(get.error)); };
          };
        });
      }
    } catch (e) { out.idbError = String(e); }
    try { out.cacheKeys = await caches.keys(); } catch (e) { out.cacheError = String(e); }
    window.__storage = out;
    document.getElementById('out').textContent = JSON.stringify(out);
    document.title = 'poc-read-storage';
  })();
</script>
</body></html>
"#;
