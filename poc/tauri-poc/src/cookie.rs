//! WKWebsiteDataStore / WKHTTPCookieStore access via objc2.
//!
//! Main-thread safety:
//! - `WKWebsiteDataStore`, `WKHTTPCookieStore` are `MainThreadOnly`; they are only ever created
//!   and used inside closures dispatched with `AppHandle::run_on_main_thread`.
//! - Async completion handlers retain the `WKWebsiteDataStore` and `WKHTTPCookieStore` inside the
//!   block itself so the objects live exactly until WebKit invokes the callback (the probe showed
//!   callbacks never fire if the store is dropped early).
//! - Callers on worker threads wait on an `mpsc` channel with a timeout.
//!
//! Fixed store identifiers (frozen; changing them loses existing cookies):
//!   account   A = UUIDv5(NAMESPACE_DNS, "nio-mate.account")   = 79792360-8720-5926-ae16-02009e82ee7a
//!   alternate B = UUIDv5(NAMESPACE_DNS, "nio-mate.alternate") = 2b95be6d-e324-5849-a95d-f0608c4c837b
//! `WKWebsiteDataStore.dataStoreForIdentifier:` requires macOS 14.0+ (wry silently falls back to
//! the default store below macOS 14; the app refuses to launch login windows on < 14).

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_foundation::{
    NSArray, NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName,
    NSHTTPCookiePath, NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
    NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSNumber, NSString, NSUUID,
};
use objc2_web_kit::{WKWebsiteDataRecord, WKWebsiteDataStore};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::parse_web_login::{seed_cookie_expiry, seed_cookie_value, LOGIN_COOKIE_NAME};

pub const MIN_MACOS_MAJOR_FOR_DATA_STORE: i64 = 14;

pub const ACCOUNT_A_UUID: [u8; 16] = [
    0x79, 0x79, 0x23, 0x60, 0x87, 0x20, 0x59, 0x26, 0xae, 0x16, 0x02, 0x00, 0x9e, 0x82, 0xee, 0x7a,
];
pub const ACCOUNT_B_UUID: [u8; 16] = [
    0x2b, 0x95, 0xbe, 0x6d, 0xe3, 0x24, 0x58, 0x49, 0xa9, 0x5d, 0xf0, 0x60, 0x8c, 0x4c, 0x83, 0x7b,
];
pub const ACCOUNT_A_UUID_STR: &str = "79792360-8720-5926-ae16-02009e82ee7a";
pub const ACCOUNT_B_UUID_STR: &str = "2b95be6d-e324-5849-a95d-f0608c4c837b";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoreKind {
    A,
    B,
}

impl StoreKind {
    pub fn uuid_bytes(self) -> [u8; 16] {
        match self {
            StoreKind::A => ACCOUNT_A_UUID,
            StoreKind::B => ACCOUNT_B_UUID,
        }
    }

    pub fn uuid_str(self) -> &'static str {
        match self {
            StoreKind::A => ACCOUNT_A_UUID_STR,
            StoreKind::B => ACCOUNT_B_UUID_STR,
        }
    }

    pub fn login_label(self) -> &'static str {
        match self {
            StoreKind::A => "login-a",
            StoreKind::B => "login-b",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            StoreKind::A => "a",
            StoreKind::B => "b",
        }
    }

    pub fn parse(s: &str) -> Option<StoreKind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "a" | "account" | "0" => Some(StoreKind::A),
            "b" | "alternate" | "1" => Some(StoreKind::B),
            _ => None,
        }
    }

}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieSnapshot {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    /// Epoch seconds (NSHTTPCookie.expiresDate), None for session cookies.
    pub expires_at: Option<f64>,
    pub secure: bool,
    pub http_only: bool,
    /// "strict" | "lax" | "none" as reported by NSHTTPCookie.sameSitePolicy().
    pub same_site: Option<String>,
    pub session_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordSummary {
    pub display_name: String,
    pub data_types: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearReport {
    pub removed_records: Vec<RecordSummary>,
    pub deleted_cookies: usize,
    /// Cookie counts observed during the post-removal verification loop (200 ms apart).
    pub verification_counts: Vec<usize>,
    pub remaining_cookies: Vec<CookieSnapshot>,
    pub remaining_records: Vec<RecordSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InjectedCookie {
    pub store: StoreKind,
    pub name: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub same_site: Option<String>,
    pub expires_at: f64,
    pub value_len: usize,
    pub value_sha256_prefix: String,
}

/// Run a closure on the main thread (MainThreadMarker is only valid there).
pub fn run_on_main<F: FnOnce(MainThreadMarker) + Send + 'static>(
    app: &AppHandle,
    f: F,
) -> Result<(), String> {
    app.run_on_main_thread(move || {
        let mtm = MainThreadMarker::new().expect("run_on_main_thread must execute on the main thread");
        f(mtm);
    })
    .map_err(|e| format!("run_on_main_thread: {e}"))
}

fn website_data_store(store: StoreKind, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    let uuid = NSUUID::from_bytes(store.uuid_bytes());
    // macOS 14+; throws (NSException) if identifier is all zeroes (ours are fixed UUIDv5).
    unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) }
}

fn default_website_data_store(mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    unsafe { WKWebsiteDataStore::defaultDataStore(mtm) }
}

pub fn snapshot_cookie(cookie: &NSHTTPCookie) -> CookieSnapshot {
    CookieSnapshot {
        name: cookie.name().to_string(),
        value: cookie.value().to_string(),
        domain: cookie.domain().to_string(),
        path: cookie.path().to_string(),
        expires_at: cookie.expiresDate().map(|d| d.timeIntervalSince1970()),
        secure: cookie.isSecure(),
        http_only: cookie.isHTTPOnly(),
        same_site: cookie.sameSitePolicy().map(|p| p.to_string()),
        session_only: cookie.isSessionOnly(),
    }
}

fn read_store_on_main<F: FnOnce(Vec<CookieSnapshot>) + Send + 'static>(
    app: &AppHandle,
    store: Option<StoreKind>,
    on_result: F,
) -> Result<(), String> {
    run_on_main(app, move |mtm| {
        let wds = match store {
            Some(k) => website_data_store(k, mtm),
            None => default_website_data_store(mtm),
        };
        let cs = unsafe { wds.httpCookieStore() };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let on_result = RefCell::new(Some(on_result));
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let _keep = (&wds_keep, &cs_keep);
            let arr = unsafe { cookies.as_ref() };
            let snaps: Vec<CookieSnapshot> = arr.iter().map(|c| snapshot_cookie(&c)).collect();
            if let Some(f) = on_result.borrow_mut().take() {
                f(snaps);
            }
        });
        unsafe { cs.getAllCookies(&block) };
    })
}

fn read_store_sync(
    app: &AppHandle,
    store: Option<StoreKind>,
    timeout: Duration,
) -> Result<Vec<CookieSnapshot>, String> {
    let (tx, rx) = mpsc::channel::<Vec<CookieSnapshot>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    read_store_on_main(app, store, move |snaps| {
        if let Some(s) = tx.lock().unwrap().take() {
            let _ = s.send(snaps);
        }
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("getAllCookies timed out after {:?}", timeout))
}

/// Enumerate all cookies in an isolated account store (WKHTTPCookieStore.getAllCookies).
pub fn read_cookies_sync(
    app: &AppHandle,
    store: StoreKind,
    timeout: Duration,
) -> Result<Vec<CookieSnapshot>, String> {
    read_store_sync(app, Some(store), timeout)
}

/// Enumerate cookies in the default (non-isolated) data store — used only for isolation checks.
pub fn read_default_cookies_sync(
    app: &AppHandle,
    timeout: Duration,
) -> Result<Vec<CookieSnapshot>, String> {
    read_store_sync(app, None, timeout)
}

fn make_site_cookie(
    name: &str,
    value: &str,
    domain: &str,
    path: &str,
    expires_at: f64,
    secure: bool,
    same_site: Option<&NSString>,
) -> Option<Retained<NSHTTPCookie>> {
    let props = NSMutableDictionary::<NSHTTPCookiePropertyKey, AnyObject>::new();
    let ns_name = NSString::from_str(name);
    let ns_value = NSString::from_str(value);
    let ns_domain = NSString::from_str(domain);
    let ns_path = NSString::from_str(path);
    let expires = NSDate::dateWithTimeIntervalSince1970(expires_at);
    let secure_num = NSNumber::numberWithBool(secure);
    unsafe {
        props.insert(NSHTTPCookieName, &ns_name);
        props.insert(NSHTTPCookieValue, &ns_value);
        props.insert(NSHTTPCookieDomain, &ns_domain);
        props.insert(NSHTTPCookiePath, &ns_path);
        props.insert(NSHTTPCookieExpires, &expires);
        props.insert(NSHTTPCookieSecure, &secure_num);
        if let Some(ss) = same_site {
            props.insert(NSHTTPCookieSameSitePolicy, ss);
        }
    }
    // No public HTTPOnly property key exists on NSHTTPCookiePropertyKey; Electron's
    // seedSiteCookie does not set HttpOnly either (parity).
    unsafe { NSHTTPCookie::cookieWithProperties(&props) }
}

#[derive(Debug, Clone)]
struct CookieSpec {
    name: String,
    value: String,
    domain: String,
    path: String,
    expires_at: f64,
    secure: bool,
    same_site_lax: bool,
}

fn set_cookie_spec_sync(
    app: &AppHandle,
    store: StoreKind,
    spec: CookieSpec,
    timeout: Duration,
) -> Result<(), String> {
    let (tx, rx) = mpsc::channel::<()>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    run_on_main(app, move |mtm| {
        let wds = website_data_store(store, mtm);
        let cs = unsafe { wds.httpCookieStore() };
        let same_site: Option<&NSString> = if spec.same_site_lax {
            Some(unsafe { NSHTTPCookieSameSiteLax })
        } else {
            None
        };
        let Some(cookie) = make_site_cookie(
            &spec.name,
            &spec.value,
            &spec.domain,
            &spec.path,
            spec.expires_at,
            spec.secure,
            same_site,
        ) else {
            if let Some(s) = tx.lock().unwrap().take() {
                let _ = s.send(());
            }
            return;
        };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let cookie_keep = cookie.clone();
        let block = RcBlock::new(move || {
            let _keep = (&wds_keep, &cs_keep, &cookie_keep);
            if let Some(s) = tx.lock().unwrap().take() {
                let _ = s.send(());
            }
        });
        unsafe { cs.setCookie_completionHandler(&cookie, Some(&block)) };
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("setCookie timed out after {:?}", timeout))
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Inject a `nio-account-info` cookie exactly like Electron `seedSiteCookie`:
/// name `nio-account-info`, domain `.nio.cn`, path `/`, Secure, SameSite=Lax, expiry
/// `floor(expiresAt/1000)` or now+604800 s, value `encodeURIComponent(JSON.stringify({...}))`.
pub fn inject_site_cookie_sync(
    app: &AppHandle,
    store: StoreKind,
    token: &str,
    token_type: Option<&str>,
    user_id: &str,
    expires_at_ms: Option<f64>,
    timeout: Duration,
) -> Result<InjectedCookie, String> {
    let value = seed_cookie_value(token, token_type, user_id);
    let expires_at = seed_cookie_expiry(expires_at_ms, now_secs());
    let spec = CookieSpec {
        name: LOGIN_COOKIE_NAME.to_string(),
        value: value.clone(),
        domain: ".nio.cn".to_string(),
        path: "/".to_string(),
        expires_at,
        secure: true,
        same_site_lax: true,
    };
    set_cookie_spec_sync(app, store, spec, timeout)?;
    Ok(InjectedCookie {
        store,
        name: LOGIN_COOKIE_NAME.to_string(),
        domain: ".nio.cn".to_string(),
        path: "/".to_string(),
        secure: true,
        same_site: Some("lax".to_string()),
        expires_at,
        value_len: value.len(),
        value_sha256_prefix: sha256_hex(value.as_bytes()).chars().take(16).collect(),
    })
}

/// Minimal SHA-256 (FIPS 180-4) used only to fingerprint cookie values in evidence/UI.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

fn fetch_records_on_main<F: FnOnce(Vec<RecordSummary>) + Send + 'static>(
    app: &AppHandle,
    store: StoreKind,
    on_result: F,
) -> Result<(), String> {
    run_on_main(app, move |mtm| {
        let wds = website_data_store(store, mtm);
        let types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
        let wds_keep = wds.clone();
        let types_keep = types.clone();
        let on_result = RefCell::new(Some(on_result));
        let block = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            let _keep = (&wds_keep, &types_keep);
            let arr = unsafe { records.as_ref() };
            let out: Vec<RecordSummary> = arr
                .iter()
                .map(|r| unsafe {
                    RecordSummary {
                        display_name: r.displayName().to_string(),
                        data_types: r.dataTypes().iter().map(|s| s.to_string()).collect(),
                    }
                })
                .collect();
            if let Some(f) = on_result.borrow_mut().take() {
                f(out);
            }
        });
        unsafe { wds.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
    })
}

pub fn fetch_records_sync(
    app: &AppHandle,
    store: StoreKind,
    timeout: Duration,
) -> Result<Vec<RecordSummary>, String> {
    let (tx, rx) = mpsc::channel::<Vec<RecordSummary>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    fetch_records_on_main(app, store, move |recs| {
        if let Some(s) = tx.lock().unwrap().take() {
            let _ = s.send(recs);
        }
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("fetchDataRecords timed out after {:?}", timeout))
}

fn remove_all_data_sync(
    app: &AppHandle,
    store: StoreKind,
    timeout: Duration,
) -> Result<Vec<RecordSummary>, String> {
    let (tx, rx) = mpsc::channel::<Vec<RecordSummary>>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    run_on_main(app, move |mtm| {
        let wds = website_data_store(store, mtm);
        let types = unsafe { WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
        let wds_keep = wds.clone();
        let types_keep = types.clone();
        let block = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
            let _keep = (&wds_keep, &types_keep);
            let arr = unsafe { records.as_ref() };
            let summaries: Vec<RecordSummary> = arr
                .iter()
                .map(|r| unsafe {
                    RecordSummary {
                        display_name: r.displayName().to_string(),
                        data_types: r.dataTypes().iter().map(|s| s.to_string()).collect(),
                    }
                })
                .collect();
            let records_vec = arr.to_vec();
            let records_array = NSArray::from_retained_slice(&records_vec);
            let records_keep = records_array.clone();
            let wds_keep2 = wds_keep.clone();
            let types_keep2 = types_keep.clone();
            let tx2 = tx.clone();
            let done = RcBlock::new(move || {
                let _keep = (&wds_keep2, &types_keep2, &records_keep);
                if let Some(s) = tx2.lock().unwrap().take() {
                    let _ = s.send(summaries.clone());
                }
            });
            unsafe {
                wds_keep.removeDataOfTypes_forDataRecords_completionHandler(
                    &types_keep,
                    &records_array,
                    &done,
                );
            }
        });
        unsafe { wds.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("removeData timed out after {:?}", timeout))
}

/// Delete every cookie in the store via WKHTTPCookieStore.deleteCookie (belt-and-braces after
/// removeData for all website data types). Returns the number of cookies deleted.
fn delete_all_cookies_sync(app: &AppHandle, store: StoreKind, timeout: Duration) -> Result<usize, String> {
    let (tx, rx) = mpsc::channel::<usize>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    run_on_main(app, move |mtm| {
        let wds = website_data_store(store, mtm);
        let cs = unsafe { wds.httpCookieStore() };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let tx_inner = tx.clone();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let _keep = (&wds_keep, &cs_keep);
            let arr = unsafe { cookies.as_ref() };
            let vec = arr.to_vec();
            if vec.is_empty() {
                if let Some(s) = tx_inner.lock().unwrap().take() {
                    let _ = s.send(0);
                }
                return;
            }
            let total = vec.len();
            let remaining = Arc::new(Mutex::new(total));
            for cookie in vec {
                let wds_keep2 = wds_keep.clone();
                let cs_keep2 = cs_keep.clone();
                let remaining2 = remaining.clone();
                let tx2 = tx_inner.clone();
                let cookie_keep = cookie.clone();
                let done = RcBlock::new(move || {
                    let _keep = (&wds_keep2, &cs_keep2, &cookie_keep);
                    let mut r = remaining2.lock().unwrap();
                    *r -= 1;
                    if *r == 0 {
                        if let Some(s) = tx2.lock().unwrap().take() {
                            let _ = s.send(total);
                        }
                    }
                });
                unsafe { cs_keep.deleteCookie_completionHandler(&cookie, Some(&done)) };
            }
        });
        unsafe { cs.getAllCookies(&block) };
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("deleteCookie timed out after {:?}", timeout))
}

/// Delete only the cookie(s) with `name` from the store via WKHTTPCookieStore.deleteCookie.
/// Used by the L6 removed-cookie autotest (out-of-band removal of `nio-account-info`); other
/// cookies in the store are left untouched. Returns the number of matching cookies deleted.
pub fn delete_cookie_named_sync(
    app: &AppHandle,
    store: StoreKind,
    name: &str,
    timeout: Duration,
) -> Result<usize, String> {
    let (tx, rx) = mpsc::channel::<usize>();
    let tx = Arc::new(Mutex::new(Some(tx)));
    let target = name.to_string();
    run_on_main(app, move |mtm| {
        let wds = website_data_store(store, mtm);
        let cs = unsafe { wds.httpCookieStore() };
        let wds_keep = wds.clone();
        let cs_keep = cs.clone();
        let tx_inner = tx.clone();
        let target_inner = target.clone();
        let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let _keep = (&wds_keep, &cs_keep);
            let arr = unsafe { cookies.as_ref() };
            let matching: Vec<Retained<NSHTTPCookie>> = arr
                .iter()
                .filter(|c| c.name().to_string() == target_inner)
                .collect();
            if matching.is_empty() {
                if let Some(s) = tx_inner.lock().unwrap().take() {
                    let _ = s.send(0);
                }
                return;
            }
            let total = matching.len();
            let remaining = Arc::new(Mutex::new(total));
            for cookie in matching {
                let wds_keep2 = wds_keep.clone();
                let cs_keep2 = cs_keep.clone();
                let remaining2 = remaining.clone();
                let tx2 = tx_inner.clone();
                let cookie_keep = cookie.clone();
                let done = RcBlock::new(move || {
                    let _keep = (&wds_keep2, &cs_keep2, &cookie_keep);
                    let mut r = remaining2.lock().unwrap();
                    *r -= 1;
                    if *r == 0 {
                        if let Some(s) = tx2.lock().unwrap().take() {
                            let _ = s.send(total);
                        }
                    }
                });
                unsafe { cs_keep.deleteCookie_completionHandler(&cookie, Some(&done)) };
            }
        });
        unsafe { cs.getAllCookies(&block) };
    })?;
    rx.recv_timeout(timeout)
        .map_err(|_| format!("deleteCookie({name}) timed out after {:?}", timeout))
}

/// Clear ONE isolated store: remove all website data (cookies, localStorage, IndexedDB, caches…)
/// via fetchDataRecords + removeData over `allWebsiteDataTypes`, then delete any leftover cookies
/// via WKHTTPCookieStore.deleteCookie, then verify cookies and records are empty.
/// Other stores (the alternate account store and the default store) are never touched.
pub fn clear_store_sync(app: &AppHandle, store: StoreKind, timeout: Duration) -> Result<ClearReport, String> {
    // 1) Delete cookies through the live WKHTTPCookieStore first: removeData deletes the on-disk
    //    cookie file, but WebKit's in-memory cookie storage for a store session can still hold
    //    the cookies and re-expose/re-flush them later (observed after a post-destroy reload).
    //    deleteCookie removes them from the live cookie storage as well as from disk.
    let mut deleted_cookies = delete_all_cookies_sync(app, store, timeout)?;
    // 2) Remove all website data types (cookies, localStorage, IndexedDB, caches, ...) for the
    //    store via fetchDataRecords + removeData.
    let removed_records = remove_all_data_sync(app, store, timeout)?;
    // 3) Delete any cookie that is still visible, then verify over a settle window (200 ms
    //    steps). A store session that was just reloaded after its last webview closed can
    //    briefly re-expose stale in-memory cookies ~0.2-0.6 s after the clear, so require the
    //    store to stay empty for 8 consecutive reads (~1.6 s) and delete anything that appears.
    deleted_cookies += delete_all_cookies_sync(app, store, timeout)?;
    let mut consecutive_empty = 0;
    let mut verification_counts: Vec<usize> = Vec::new();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(200));
        let seen = read_cookies_sync(app, store, timeout)?;
        verification_counts.push(seen.len());
        if seen.is_empty() {
            consecutive_empty += 1;
            if consecutive_empty >= 8 {
                break;
            }
        } else {
            consecutive_empty = 0;
            deleted_cookies += delete_all_cookies_sync(app, store, timeout)?;
        }
    }
    let remaining_cookies = read_cookies_sync(app, store, timeout)?;
    let remaining_records = fetch_records_sync(app, store, timeout)?;
    Ok(ClearReport {
        removed_records,
        deleted_cookies,
        verification_counts,
        remaining_cookies,
        remaining_records,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_store_identifiers_are_frozen() {
        assert_eq!(
            ACCOUNT_A_UUID_STR,
            "79792360-8720-5926-ae16-02009e82ee7a",
            "account store UUID must stay frozen"
        );
        assert_eq!(
            ACCOUNT_B_UUID_STR,
            "2b95be6d-e324-5849-a95d-f0608c4c837b",
            "alternate store UUID must stay frozen"
        );
        assert_ne!(ACCOUNT_A_UUID, ACCOUNT_B_UUID);
        assert_ne!(ACCOUNT_A_UUID, [0u8; 16]);
        assert_ne!(ACCOUNT_B_UUID, [0u8; 16]);
        // byte form matches the canonical UUID string
        let a: String = ACCOUNT_A_UUID[..4].iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(a, "79792360");
        assert_eq!(StoreKind::parse("A"), Some(StoreKind::A));
        assert_eq!(StoreKind::parse("alternate"), Some(StoreKind::B));
        assert_eq!(StoreKind::parse("c"), None);
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // fixtures/session/vectors.json profile rule: sha256("user-1").hex.slice(0,24)
        assert_eq!(&sha256_hex(b"user-1")[..24], "c6c289e49e9c05b214586038");
    }
}
