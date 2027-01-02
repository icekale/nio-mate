//! Pure-Rust Tongdun (TrustDevice) Black-Box for NIO website login.
//!
//! `fm.js` (TrustDeviceJs Pro v3.9.3) builds a device payload and gets a 23-character `tokenId`
//! from `palm.nio.com/web3_8/profile.json`; it then decorates the token into the 26-character
//! `Black-Box` header. This module does the same without a browser:
//!
//! 1. Loads the per-install random seed from `data_dir/login-device-profile.json` (0600) and
//!    derives a unique synthetic device profile from it ([`DeviceProfile`]).
//! 2. Generates the 11 device fields from that profile:
//!    - `a b c d g f` — shape-compatible browser signals, SM4-CBC/PKCS#7 sealed (`QQOOO0`);
//!    - `e` — the per-install device id;
//!    - `v` — SDK version marker; `w = seal(v)`; `ct = seal(elapsed_ms)`;
//!    - `idf` — RSA PKCS#1 v1.5 encryption of the fresh timestamp string.
//! 3. Signs the query with MurmurHash3 x64 128 (`h`), requests `profile.json`, reads the new
//!    `tokenId` and decorates it into 26 characters.
//!
//! No captured device fields live in the repository; only the algorithm and a per-install seed
//! on the user's own machine.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rand::Rng;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use serde_json::Value;

use crate::device_profile::{DeviceProfile, SyntheticFields, SDK_VERSION_MARKER};

const PROFILE_URL: &str = "https://palm.nio.com/web3_8/profile.json";
const PARTNER: &str = "nio";
const APP_NAME_LOGIN: &str = "nio_h5_login";
const APP_NAME_MYSTERY_BOX: &str = "community-app-h5";
/// ONVO's daily card is on a page of its own app.
const APP_NAME_ONVO_CARD: &str = "alps-personalized-marketing-h5";
const ONVO_CARD_ORIGIN: &str = "https://app.onvo.cn";
const LOGIN_ORIGIN: &str = "https://www.nio.cn";
/// Public key embedded in `fm.js`, used only to encrypt the `idf` timestamp.
const RSA_PUBLIC_KEY_B64: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQCuR3+MuPOVYuAKOS6O+J/ds+JAesgyFforFupDiDBBMTItdXyMrG6gUPFxj/pT/9uQSq8Zxl7BrdiKdi0G2ppEn4Nym+VRLTv2+lNa3kvlrj25Lop7wDZkVRecK5oDvdaQHrm4KKiF7jZNbHEreWGsINLpGvzBMRNztRtOJ6+XEQIDAQAB";
const BASE62: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const HEX: &[u8; 16] = b"0123456789abcdef";
const SM4_IV: [u8; 16] = *b"1234567812345678";
/// Server-issued `xxid` values per Tongdun app name, mirroring the SDK's stored cookie (`e`).
const XXID_FILE: &str = "blackbox-xxid.json";

// ---------------------------------------------------------------------------------------------
// SM4-CBC / PKCS#7 — the `QQOOO0` seal used by `fm.js` for `w`, `ct`, `a`, `b`, `c`, `d`, `g`, `f`
// ---------------------------------------------------------------------------------------------

const SM4_SBOX: [u8; 256] = [
    0xd6, 0x90, 0xe9, 0xfe, 0xcc, 0xe1, 0x3d, 0xb7, 0x16, 0xb6, 0x14, 0xc2, 0x28, 0xfb, 0x2c, 0x05,
    0x2b, 0x67, 0x9a, 0x76, 0x2a, 0xbe, 0x04, 0xc3, 0xaa, 0x44, 0x13, 0x26, 0x49, 0x86, 0x06, 0x99,
    0x9c, 0x42, 0x50, 0xf4, 0x91, 0xef, 0x98, 0x7a, 0x33, 0x54, 0x0b, 0x43, 0xed, 0xcf, 0xac, 0x62,
    0xe4, 0xb3, 0x1c, 0xa9, 0xc9, 0x08, 0xe8, 0x95, 0x80, 0xdf, 0x94, 0xfa, 0x75, 0x8f, 0x3f, 0xa6,
    0x47, 0x07, 0xa7, 0xfc, 0xf3, 0x73, 0x17, 0xba, 0x83, 0x59, 0x3c, 0x19, 0xe6, 0x85, 0x4f, 0xa8,
    0x68, 0x6b, 0x81, 0xb2, 0x71, 0x64, 0xda, 0x8b, 0xf8, 0xeb, 0x0f, 0x4b, 0x70, 0x56, 0x9d, 0x35,
    0x1e, 0x24, 0x0e, 0x5e, 0x63, 0x58, 0xd1, 0xa2, 0x25, 0x22, 0x7c, 0x3b, 0x01, 0x21, 0x78, 0x87,
    0xd4, 0x00, 0x46, 0x57, 0x9f, 0xd3, 0x27, 0x52, 0x4c, 0x36, 0x02, 0xe7, 0xa0, 0xc4, 0xc8, 0x9e,
    0xea, 0xbf, 0x8a, 0xd2, 0x40, 0xc7, 0x38, 0xb5, 0xa3, 0xf7, 0xf2, 0xce, 0xf9, 0x61, 0x15, 0xa1,
    0xe0, 0xae, 0x5d, 0xa4, 0x9b, 0x34, 0x1a, 0x55, 0xad, 0x93, 0x32, 0x30, 0xf5, 0x8c, 0xb1, 0xe3,
    0x1d, 0xf6, 0xe2, 0x2e, 0x82, 0x66, 0xca, 0x60, 0xc0, 0x29, 0x23, 0xab, 0x0d, 0x53, 0x4e, 0x6f,
    0xd5, 0xdb, 0x37, 0x45, 0xde, 0xfd, 0x8e, 0x2f, 0x03, 0xff, 0x6a, 0x72, 0x6d, 0x6c, 0x5b, 0x51,
    0x8d, 0x1b, 0xaf, 0x92, 0xbb, 0xdd, 0xbc, 0x7f, 0x11, 0xd9, 0x5c, 0x41, 0x1f, 0x10, 0x5a, 0xd8,
    0x0a, 0xc1, 0x31, 0x88, 0xa5, 0xcd, 0x7b, 0xbd, 0x2d, 0x74, 0xd0, 0x12, 0xb8, 0xe5, 0xb4, 0xb0,
    0x89, 0x69, 0x97, 0x4a, 0x0c, 0x96, 0x77, 0x7e, 0x65, 0xb9, 0xf1, 0x09, 0xc5, 0x6e, 0xc6, 0x84,
    0x18, 0xf0, 0x7d, 0xec, 0x3a, 0xdc, 0x4d, 0x20, 0x79, 0xee, 0x5f, 0x3e, 0xd7, 0xcb, 0x39, 0x48,
];
const SM4_FK: [u32; 4] = [0xa3b1_bac6, 0x56aa_3350, 0x677d_9197, 0xb270_22dc];
const SM4_CK: [u32; 32] = [
    0x0007_0e15,
    0x1c23_2a31,
    0x383f_464d,
    0x545b_6269,
    0x7077_7e85,
    0x8c93_9aa1,
    0xa8af_b6bd,
    0xc4cb_d2d9,
    0xe0e7_eef5,
    0xfc03_0a11,
    0x181f_262d,
    0x343b_4249,
    0x5057_5e65,
    0x6c73_7a81,
    0x888f_969d,
    0xa4ab_b2b9,
    0xc0c7_ced5,
    0xdce3_eaf1,
    0xf8ff_060d,
    0x141b_2229,
    0x3037_3e45,
    0x4c53_5a61,
    0x686f_767d,
    0x848b_9299,
    0xa0a7_aeb5,
    0xbcc3_cad1,
    0xd8df_e6ed,
    0xf4fb_0209,
    0x1017_1e25,
    0x2c33_3a41,
    0x484f_565d,
    0x646b_7279,
];

fn sm4_tau(value: u32) -> u32 {
    let mut out = 0u32;
    for shift in [24, 16, 8, 0] {
        let byte = ((value >> shift) & 0xff) as usize;
        out = (out << 8) | u32::from(SM4_SBOX[byte]);
    }
    out
}

fn sm4_linear(value: u32) -> u32 {
    value
        ^ value.rotate_left(2)
        ^ value.rotate_left(10)
        ^ value.rotate_left(18)
        ^ value.rotate_left(24)
}

fn sm4_linear_key(value: u32) -> u32 {
    value ^ value.rotate_left(13) ^ value.rotate_left(23)
}

fn sm4_round_keys(key: &[u8; 16]) -> [u32; 32] {
    let mut state = [0u32; 4];
    for index in 0..4 {
        state[index] = u32::from_be_bytes([
            key[index * 4],
            key[index * 4 + 1],
            key[index * 4 + 2],
            key[index * 4 + 3],
        ]) ^ SM4_FK[index];
    }
    let mut keys = [0u32; 32];
    for index in 0..32 {
        let input = state[(index + 1) % 4]
            ^ state[(index + 2) % 4]
            ^ state[(index + 3) % 4]
            ^ SM4_CK[index];
        let next = state[index % 4] ^ sm4_linear_key(sm4_tau(input));
        state[index % 4] = next;
        keys[index] = next;
    }
    keys
}

fn sm4_encrypt_block(block: &[u8; 16], round_keys: &[u32; 32]) -> [u8; 16] {
    let mut state = [0u32; 4];
    for index in 0..4 {
        state[index] = u32::from_be_bytes([
            block[index * 4],
            block[index * 4 + 1],
            block[index * 4 + 2],
            block[index * 4 + 3],
        ]);
    }
    for &key in round_keys {
        let mixed = sm4_tau(state[1] ^ state[2] ^ state[3] ^ key);
        let next = state[0] ^ sm4_linear(mixed);
        state[0] = state[1];
        state[1] = state[2];
        state[2] = state[3];
        state[3] = next;
    }
    let mut out = [0u8; 16];
    for index in 0..4 {
        out[index * 4..index * 4 + 4].copy_from_slice(&state[3 - index].to_be_bytes());
    }
    out
}

/// `QQOOO0` equivalent: SM4-CBC with PKCS#7 padding, fixed IV, key = first 16 ASCII characters of
/// the request timestamp string, output standard base64.
pub fn seal_sm4_cbc(plain: &str, key: &str) -> Result<String, String> {
    let key_bytes: [u8; 16] = key
        .as_bytes()
        .try_into()
        .map_err(|_| "SM4 key must be 16 bytes".to_string())?;
    let round_keys = sm4_round_keys(&key_bytes);
    let mut data = plain.as_bytes().to_vec();
    let padding = 16 - (data.len() % 16);
    data.extend(std::iter::repeat_n(padding as u8, padding));
    let mut previous = SM4_IV;
    let mut ciphertext = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut block = [0u8; 16];
        for index in 0..16 {
            block[index] = chunk[index] ^ previous[index];
        }
        previous = sm4_encrypt_block(&block, &round_keys);
        ciphertext.extend_from_slice(&previous);
    }
    Ok(STANDARD.encode(ciphertext))
}

/// RSA PKCS#1 v1.5 encryption of the `idf` timestamp string (the public key from `fm.js`).
fn rsa_timestamp(timestamp: &str) -> Result<String, String> {
    let der = STANDARD
        .decode(RSA_PUBLIC_KEY_B64)
        .map_err(|_| "内嵌同盾公钥无效".to_string())?;
    let key =
        RsaPublicKey::from_public_key_der(&der).map_err(|_| "内嵌同盾公钥无效".to_string())?;
    let mut rng = rand::thread_rng();
    let ciphertext = key
        .encrypt(&mut rng, Pkcs1v15Encrypt, timestamp.as_bytes())
        .map_err(|err| format!("同盾时间戳加密失败: {err}"))?;
    Ok(STANDARD.encode(ciphertext))
}

// ---------------------------------------------------------------------------------------------
// MurmurHash3 x64 128 (fm.js `hash128`), token decoration, profile request
// ---------------------------------------------------------------------------------------------

/// `encodeURIComponent`: letters, digits and `-_.!~*'()` stay literal, everything else is `%XX`.
fn encode_component(value: &str) -> String {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let literal = matches!(
            byte,
            b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')'
        );
        if literal {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX_UPPER[usize::from(byte >> 4)]));
            out.push(char::from(HEX_UPPER[usize::from(byte & 0x0f)]));
        }
    }
    out
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

/// MurmurHash3 x64 128-bit, seed 0, returned as 32 lowercase hex characters (h1 then h2).
pub fn murmur3_x64_128_hex(data: &[u8]) -> String {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let mut h1: u64 = 0;
    let mut h2: u64 = 0;

    let (chunks, tail) = data.as_chunks::<16>();
    for chunk in chunks {
        let mut k1 = u64::from_le_bytes(chunk[0..8].try_into().expect("8 bytes"));
        let mut k2 = u64::from_le_bytes(chunk[8..16].try_into().expect("8 bytes"));

        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1.rotate_left(27).wrapping_add(h2);
        h1 = h1.wrapping_mul(5).wrapping_add(0x52dc_e729);

        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2.rotate_left(31).wrapping_add(h1);
        h2 = h2.wrapping_mul(5).wrapping_add(0x3849_5ab5);
    }

    let mut k1: u64 = 0;
    let mut k2: u64 = 0;
    for (index, &byte) in tail.iter().enumerate() {
        if index < 8 {
            k1 |= u64::from(byte) << (8 * index);
        } else {
            k2 |= u64::from(byte) << (8 * (index - 8));
        }
    }
    if tail.len() > 8 {
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
    }
    if !tail.is_empty() {
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
    }

    let len = data.len() as u64;
    h1 ^= len;
    h2 ^= len;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);

    format!("{h1:016x}{h2:016x}")
}

/// Decorates a 23-character `tokenId` into the 26-character Black-Box, using the supplied
/// three base62 characters as the inserted noise (the SDK uses `Math.random()` for these).
fn salt_with_chars(token: &str, noise: [char; 3]) -> Result<String, String> {
    if token.len() != 23 || !token.is_ascii() {
        return Err(format!("同盾 tokenId 格式异常（长度 {}）", token.len()));
    }
    let first = token
        .as_bytes()
        .first()
        .and_then(|byte| char::from(*byte).to_digit(16))
        .ok_or_else(|| "同盾 tokenId 首字符不是十六进制".to_string())?;
    let mut out = String::with_capacity(26);
    out.push(char::from(b'g' + first as u8));
    out.push_str(&token[1..4]);
    out.push(noise[0]);
    out.push_str(&token[4..14]);
    out.push(noise[1]);
    out.push_str(&token[14..22]);
    out.push(noise[2]);
    out.push_str(&token[22..23]);
    Ok(out)
}

/// `tokenId` (23 chars) -> `Black-Box` (26 chars) with fresh random decoration characters.
pub fn blackbox_from_token(token: &str) -> Result<String, String> {
    let mut rng = rand::thread_rng();
    let noise = [
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
        char::from(BASE62[rng.gen_range(0..BASE62.len())]),
    ];
    salt_with_chars(token, noise)
}

fn fresh_ids() -> (String, String) {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let mut rng = rand::thread_rng();
    let random_hex: String = (0..13)
        .map(|_| char::from(HEX[rng.gen_range(0..16)]))
        .collect();
    let token_id = format!("nio-{millis}-{random_hex}");
    let callback = format!("_{millis}_{}", rng.gen_range(0..10_000));
    (token_id, callback)
}

/// Parses the JSONP answer of `profile.json` and returns `result.tokenId`.
pub fn parse_profile_response(body: &str) -> Result<String, String> {
    parse_profile_result(body).map(|(token, _)| token)
}

fn parse_profile_result(body: &str) -> Result<(String, Option<String>), String> {
    let body = body.trim();
    let open = body
        .find('(')
        .ok_or_else(|| "同盾 profile 响应不是 JSONP".to_string())?;
    let close = body
        .rfind(')')
        .ok_or_else(|| "同盾 profile 响应不是 JSONP".to_string())?;
    if close <= open {
        return Err("同盾 profile 响应不是 JSONP".to_string());
    }
    let value: Value = serde_json::from_str(&body[open + 1..close])
        .map_err(|err| format!("同盾 profile 响应解析失败: {err}"))?;
    let code = value["code"].as_str().unwrap_or_default();
    if code != "000" {
        let desc = value["desc"].as_str().unwrap_or_default();
        return Err(format!("同盾 profile 返回 {code} {desc}")
            .trim()
            .to_string());
    }
    let token = value["result"]["tokenId"]
        .as_str()
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "同盾 profile 未返回 tokenId".to_string())?;
    let xxid = value["result"]["xxid"]
        .as_str()
        .map(str::to_string)
        .filter(|value| valid_xxid(value));
    Ok((token, xxid))
}

fn valid_xxid(value: &str) -> bool {
    (16..=256).contains(&value.len())
        && value.is_ascii()
        && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn load_xxids(data_dir: &Path) -> BTreeMap<String, String> {
    std::fs::read(data_dir.join(XXID_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_xxid(data_dir: &Path, app_name: &str, xxid: &str) {
    if !valid_xxid(xxid) {
        return;
    }
    let mut map = load_xxids(data_dir);
    if map.get(app_name).map(String::as_str) == Some(xxid) {
        return;
    }
    map.insert(app_name.to_string(), xxid.to_string());
    if let Ok(bytes) = serde_json::to_vec(&map) {
        let _ = nio_auth::write_private_atomic(&data_dir.join(XXID_FILE), &bytes);
    }
}

/// Builds the signed query for `profile.json` from a profile, timestamp and elapsed value.
fn build_profile_query(
    fields: &SyntheticFields,
    sealed: &SealedFields,
    token_id: &str,
    callback: &str,
    app_name: &str,
) -> String {
    let values: [(&str, &str); 11] = [
        ("a", &sealed.a),
        ("b", &sealed.b),
        ("c", &sealed.c),
        ("d", &sealed.d),
        ("g", &sealed.g),
        ("f", &sealed.f),
        ("e", &fields.e),
        ("v", SDK_VERSION_MARKER),
        ("idf", &sealed.idf),
        ("w", &sealed.w),
        ("ct", &sealed.ct),
    ];
    let mut parts = Vec::with_capacity(15);
    parts.push(format!("partner={}", encode_component(PARTNER)));
    parts.push(format!("app_name={}", encode_component(app_name)));
    parts.push(format!("token_id={}", encode_component(token_id)));
    for (key, value) in values {
        parts.push(format!("{key}={}", encode_component(value)));
    }
    parts.push(format!("_callback={}", encode_component(callback)));
    parts.join("&")
}

struct SealedFields {
    a: String,
    b: String,
    c: String,
    d: String,
    g: String,
    f: String,
    idf: String,
    w: String,
    ct: String,
}

/// Seals a profile's plaintext fields with the SM4 key derived from the first 16 characters of
/// `timestamp` and RSA-encrypts the timestamp itself (`idf`).
fn seal_fields(
    profile: &DeviceProfile,
    timestamp: &str,
    now_ms: u64,
    elapsed_ms: u64,
    page_url_encoded: &str,
) -> Result<(SyntheticFields, SealedFields), String> {
    let key = timestamp
        .get(..16)
        .ok_or_else(|| "同盾时间戳格式异常".to_string())?;
    let fields = profile.synthesized_fields_for_page(now_ms, page_url_encoded);
    let sealed = SealedFields {
        a: seal_sm4_cbc(&fields.a, key)?,
        b: seal_sm4_cbc(&fields.b, key)?,
        c: seal_sm4_cbc(&fields.c, key)?,
        d: seal_sm4_cbc(&fields.d, key)?,
        g: seal_sm4_cbc(&fields.g, key)?,
        f: seal_sm4_cbc(&fields.f, key)?,
        idf: rsa_timestamp(timestamp)?,
        w: seal_sm4_cbc(SDK_VERSION_MARKER, key)?,
        ct: seal_sm4_cbc(&elapsed_ms.to_string(), key)?,
    };
    Ok((fields, sealed))
}

/// Everything needed to issue one profile request: fresh timestamp string and its sealed fields.
fn prepare_request(
    profile: &DeviceProfile,
    now_ms: u64,
    elapsed_ms: u64,
    page_url_encoded: &str,
) -> Result<(String, SyntheticFields, SealedFields), String> {
    let mut rng = rand::thread_rng();
    let timestamp = format!("{now_ms}-{:06}", rng.gen_range(0..1_000_000));
    let (fields, sealed) = seal_fields(profile, &timestamp, now_ms, elapsed_ms, page_url_encoded)?;
    Ok((timestamp, fields, sealed))
}

async fn fetch_blackbox_at(
    http: &reqwest::Client,
    profile_url: &str,
    data_dir: &Path,
    profile: &DeviceProfile,
    (app_name, origin): (&str, &str),
    page_url_encoded: &str,
) -> Result<String, String> {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let elapsed_ms: u64 = rand::thread_rng().gen_range(900..2400);
    let (_timestamp, mut fields, sealed) =
        prepare_request(profile, now_ms, elapsed_ms, page_url_encoded)?;
    // Like `fm.js`, carry the server-issued `xxid` back as `e` on the next request of this app.
    if let Some(saved) = load_xxids(data_dir)
        .get(app_name)
        .cloned()
        .filter(|value| valid_xxid(value))
    {
        fields.e = saved;
    }
    let (token_id, callback) = fresh_ids();
    let query = build_profile_query(&fields, &sealed, &token_id, &callback, app_name);
    let signature = murmur3_x64_128_hex(format!("?{query}").as_bytes());
    let url = format!("{profile_url}?{query}&h={signature}");
    let url = url::Url::parse(&url).map_err(|err| err.to_string())?;
    let response = http
        .get(url.clone())
        .header("Accept", "*/*")
        .header("Referer", format!("{origin}/"))
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|err| nio_fetch::unreached(&url, &err))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("同盾 profile HTTP {}", status.as_u16()));
    }
    let body = response
        .text()
        .await
        .map_err(|err| nio_fetch::unreached(&url, &err))?;
    nio_fetch::reached(&url);
    let (token, xxid) = parse_profile_result(&body)?;
    if let Some(xxid) = xxid.as_deref() {
        save_xxid(data_dir, app_name, xxid);
    }
    blackbox_from_token(&token)
}

/// Requests a fresh login Black-Box using this installation's generated device profile.
pub async fn fetch_login_blackbox(
    http: &reqwest::Client,
    data_dir: &Path,
) -> Result<String, String> {
    let profile = DeviceProfile::load_or_create(data_dir)?;
    fetch_blackbox_at(
        http,
        PROFILE_URL,
        data_dir,
        &profile,
        (APP_NAME_LOGIN, LOGIN_ORIGIN),
        crate::device_profile::LOGIN_PAGE_ENCODED,
    )
    .await
}

async fn fetch_mystery_box_blackbox_at(
    http: &reqwest::Client,
    data_dir: &Path,
    page_url: &str,
    profile_url: &str,
) -> Result<String, String> {
    let profile = DeviceProfile::load_or_create(data_dir)?;
    let page_url_encoded = encode_component(page_url);
    let app = if page_url.starts_with(ONVO_CARD_ORIGIN) {
        (APP_NAME_ONVO_CARD, ONVO_CARD_ORIGIN)
    } else {
        (APP_NAME_MYSTERY_BOX, LOGIN_ORIGIN)
    };
    fetch_blackbox_at(
        http,
        profile_url,
        data_dir,
        &profile,
        app,
        &page_url_encoded,
    )
    .await
}

/// Requests a fresh mystery-box (`community-app-h5`) Black-Box without any browser. Used by the
/// Docker daemon when no desktop WebView socket is available.
pub async fn fetch_mystery_box_blackbox(data_dir: &Path, page_url: &str) -> Result<String, String> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(crate::login::LOGIN_USER_AGENT)
        .build()
        .map_err(|err| format!("无法创建盲盒指纹客户端: {err}"))?;
    fetch_mystery_box_blackbox_at(&http, data_dir, page_url, PROFILE_URL).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn vectors() -> Value {
        serde_json::from_str(include_str!(
            "../../../fixtures/login/blackbox-vectors.json"
        ))
        .unwrap()
    }

    fn unsalt(blackbox: &str) -> String {
        let first = blackbox.as_bytes()[0].wrapping_sub(b'g');
        format!(
            "{:x}{}{}{}{}",
            first,
            &blackbox[1..4],
            &blackbox[5..15],
            &blackbox[16..24],
            &blackbox[25..26]
        )
    }

    #[test]
    fn murmur3_matches_the_reference_vectors() {
        for item in vectors()["murmur3_x64_128"].as_array().unwrap() {
            let input = item["input"].as_str().unwrap();
            assert_eq!(
                murmur3_x64_128_hex(input.as_bytes()),
                item["expected"].as_str().unwrap(),
                "input={input:?}"
            );
        }
    }

    #[test]
    fn sm4_matches_the_standard_block_vector_and_a_cbc_vector() {
        let key: [u8; 16] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let round_keys = sm4_round_keys(&key);
        let block: [u8; 16] = [
            0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54,
            0x32, 0x10,
        ];
        let encrypted = sm4_encrypt_block(&block, &round_keys);
        assert_eq!(
            encrypted,
            [
                0x68, 0x1e, 0xdf, 0x34, 0xd2, 0x06, 0x96, 0x5e, 0x86, 0xb3, 0xe9, 0x4f, 0x53, 0x6e,
                0x42, 0x46
            ]
        );
        let vector = &vectors()["sm4_cbc"];
        assert_eq!(
            seal_sm4_cbc(
                vector["plain"].as_str().unwrap(),
                vector["key"].as_str().unwrap()
            )
            .unwrap(),
            vector["expected"].as_str().unwrap()
        );
    }

    #[test]
    fn salt_reproduces_the_reference_blackbox() {
        let vector = &vectors()["salt_vector"];
        let token = vector["token"].as_str().unwrap();
        let inserted = vector["inserted"].as_array().unwrap();
        let noise = [
            inserted[0].as_str().unwrap().chars().next().unwrap(),
            inserted[1].as_str().unwrap().chars().next().unwrap(),
            inserted[2].as_str().unwrap().chars().next().unwrap(),
        ];
        let blackbox = salt_with_chars(token, noise).unwrap();
        assert_eq!(blackbox, vector["blackbox"].as_str().unwrap());
        assert_eq!(blackbox.len(), 26);
        assert_eq!(unsalt(&blackbox), token);
        let random = blackbox_from_token(token).unwrap();
        assert_eq!(random.len(), 26);
        assert_eq!(unsalt(&random), token);
    }

    #[test]
    fn malformed_tokens_are_rejected() {
        assert!(blackbox_from_token("short").is_err());
        assert!(blackbox_from_token(&"z".repeat(23)).is_err());
        assert!(blackbox_from_token(&"中".repeat(23)).is_err());
    }

    #[test]
    fn profile_response_is_parsed() {
        let token = "2WPV17982783564yVeQxyf5";
        let body = format!("_1798278365_123({{\"code\":\"000\",\"result\":{{\"tokenId\":\"{token}\",\"xxid\":\"x\"}},\"desc\":\"\"}});");
        assert_eq!(parse_profile_response(&body).unwrap(), token);
        assert!(parse_profile_response("{\"code\":\"074\"}").is_err());
        assert!(
            parse_profile_response("_1({\"code\":\"074\",\"desc\":\"数据伪造\"})")
                .unwrap_err()
                .contains("074")
        );
        assert!(parse_profile_response("_1({\"code\":\"000\",\"result\":{}})").is_err());
    }

    #[test]
    fn two_installs_get_distinct_sealed_fields() {
        let now = 1_798_280_000_000u64;
        let left = DeviceProfile::from_seed([3u8; 32]);
        let right = DeviceProfile::from_seed([4u8; 32]);
        let timestamp = "1798280000000-12";
        let (lf, ls) = seal_fields(
            &left,
            timestamp,
            now,
            1200,
            crate::device_profile::LOGIN_PAGE_ENCODED,
        )
        .unwrap();
        let (rf, rs) = seal_fields(
            &right,
            timestamp,
            now,
            1200,
            crate::device_profile::LOGIN_PAGE_ENCODED,
        )
        .unwrap();
        assert_ne!(lf.e, rf.e);
        assert_ne!(ls.a, rs.a);
        assert_ne!(ls.b, rs.b);
        assert_ne!(ls.c, rs.c);
        assert_ne!(ls.d, rs.d);
        assert_ne!(ls.g, rs.g);
        assert_eq!(ls.idf.len(), 172);
        assert_eq!(ls.w.len(), 108);
        // Same profile + same timestamp -> identical sealed fields (RSA idf uses fresh padding).
        let (again_fields, again) = seal_fields(
            &left,
            timestamp,
            now,
            1200,
            crate::device_profile::LOGIN_PAGE_ENCODED,
        )
        .unwrap();
        assert_eq!(again_fields, lf);
        assert_eq!(ls.a, again.a);
        assert_eq!(ls.d, again.d);
    }

    /// Manual network acceptance test for the Docker mystery-box path.
    #[tokio::test]
    #[ignore = "hits palm.nio.com/profile.json"]
    async fn live_mystery_box_blackbox_is_a_fresh_26_char_value() {
        let dir = std::env::temp_dir().join(format!("nio-live-bb-{}", nio_auth::random_uuid()));
        let page = "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page?drawing_task_id=plan-1&is_nav_show=false&wv=lg";
        let first = fetch_mystery_box_blackbox(&dir, page).await.unwrap();
        let second = fetch_mystery_box_blackbox(&dir, page).await.unwrap();
        for value in [&first, &second] {
            assert_eq!(value.len(), 26, "{value}");
            assert!(value.bytes().all(|b| b.is_ascii_alphanumeric()), "{value}");
        }
        assert_ne!(first, second);
        assert!(dir.join("login-device-profile.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn fetch_roundtrip_against_a_local_profile_server() {
        use axum::extract::State;
        use axum::http::Uri;
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Router;
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Option<String>>>;
        let seen: Seen = Arc::new(Mutex::new(None));
        let token = "2WPV17982783564yVeQxyf5".to_string();
        let reply_token = token.clone();
        let app = Router::new()
            .route(
                "/web3_8/profile.json",
                get(|State(seen): State<Seen>, uri: Uri| async move {
                    let query = uri.query().unwrap_or_default().to_string();
                    *seen.lock().unwrap() = Some(query.clone());
                    let (raw, h) = query.rsplit_once("&h=").unwrap();
                    assert_eq!(murmur3_x64_128_hex(format!("?{raw}").as_bytes()), h);
                    assert!(raw.contains("app_name=nio_h5_login"));
                    assert!(raw.contains("partner=nio"));
                    for key in [
                        "&a=", "&b=", "&c=", "&d=", "&g=", "&f=", "&e=", "&v=", "&idf=", "&w=",
                        "&ct=",
                    ] {
                        assert!(raw.contains(key), "missing {key}");
                    }
                    let body =
                        json!({"code":"000","result":{"tokenId":reply_token,"xxid":"x"},"desc":""});
                    (
                        [("content-type", "text/javascript")],
                        format!("_cb({body})"),
                    )
                        .into_response()
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let profile = DeviceProfile::from_seed([9u8; 32]);
        let dir = std::env::temp_dir().join(format!("nio-bb-test-{}", nio_auth::random_uuid()));
        let blackbox = fetch_blackbox_at(
            &http,
            &format!("http://{addr}/web3_8/profile.json"),
            &dir,
            &profile,
            (APP_NAME_LOGIN, LOGIN_ORIGIN),
            crate::device_profile::LOGIN_PAGE_ENCODED,
        )
        .await
        .unwrap();
        assert_eq!(blackbox.len(), 26);
        assert_eq!(unsalt(&blackbox), token);
        assert!(seen.lock().unwrap().is_some());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn mystery_box_request_uses_community_app_name_and_page() {
        use axum::extract::State;
        use axum::http::Uri;
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Router;
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Option<String>>>;
        let seen: Seen = Arc::new(Mutex::new(None));
        let token = "7WPV1700000000AbCdEfGh9".to_string();
        let reply_token = token.clone();
        let app = Router::new()
            .route(
                "/web3_8/profile.json",
                get(|State(seen): State<Seen>, uri: Uri| async move {
                    let query = uri.query().unwrap_or_default().to_string();
                    *seen.lock().unwrap() = Some(query.clone());
                    let (raw, h) = query.rsplit_once("&h=").unwrap();
                    assert_eq!(murmur3_x64_128_hex(format!("?{raw}").as_bytes()), h);
                    assert!(raw.contains("app_name=community-app-h5"));
                    assert!(raw.contains("partner=nio"));
                    for key in [
                        "&a=", "&b=", "&c=", "&d=", "&g=", "&f=", "&e=", "&v=", "&idf=", "&w=",
                        "&ct=",
                    ] {
                        assert!(raw.contains(key), "missing {key}");
                    }
                    let body =
                        json!({"code":"000","result":{"tokenId":reply_token,"xxid":"x"},"desc":""});
                    (
                        [("content-type", "text/javascript")],
                        format!("_cb({body})"),
                    )
                        .into_response()
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let dir = std::env::temp_dir().join(format!("nio-bb-test-{}", nio_auth::random_uuid()));
        let page = "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page?drawing_task_id=plan-1&is_nav_show=false&wv=lg";
        let blackbox = fetch_mystery_box_blackbox_at(
            &http,
            &dir,
            page,
            &format!("http://{addr}/web3_8/profile.json"),
        )
        .await
        .unwrap();
        assert_eq!(blackbox.len(), 26);
        assert_eq!(unsalt(&blackbox), token);
        assert!(dir.join("login-device-profile.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn onvo_app_name_and_rolling_xxid_are_kept_per_app() {
        use axum::extract::State;
        use axum::http::{HeaderMap, Uri};
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Router;
        use std::sync::{Arc, Mutex};

        type Seen = Arc<Mutex<Vec<(String, String, String)>>>;
        let seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route(
                "/web3_8/profile.json",
                get(
                    |State(seen): State<Seen>, uri: Uri, headers: HeaderMap| async move {
                        let query = uri.query().unwrap_or_default().to_string();
                        let referer = headers
                            .get("referer")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_string();
                        let raw_q = query.rsplit_once("&h=").unwrap().0;
                        let pairs: Vec<(String, String)> =
                            url::form_urlencoded::parse(raw_q.as_bytes())
                                .into_owned()
                                .collect();
                        let get_pair = |k: &str| {
                            pairs
                                .iter()
                                .find(|(name, _)| name == k)
                                .map(|(_, v)| v.clone())
                                .unwrap_or_default()
                        };
                        seen.lock()
                            .unwrap()
                            .push((get_pair("app_name"), get_pair("e"), referer));
                        let index = seen.lock().unwrap().len();
                        let token = format!("7WPV1700000000AbCdEfGh{index}");
                        let xxid = format!("server-xxid-rolling-value-{index:04}-ABCDEFGHIJKLMNOP");
                        let body =
                            json!({"code":"000","result":{"tokenId":token,"xxid":xxid},"desc":""});
                        (
                            [("content-type", "text/javascript")],
                            format!("_cb({body})"),
                        )
                            .into_response()
                    },
                ),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let dir = std::env::temp_dir().join(format!("nio-bb-xxid-{}", nio_auth::random_uuid()));
        let profile_url = format!("http://{addr}/web3_8/profile.json");
        let onvo_page =
            "https://app.onvo.cn/personalized_marketing/module_10014/hundred-day-marketing";

        let first = fetch_mystery_box_blackbox_at(&http, &dir, onvo_page, &profile_url)
            .await
            .unwrap();
        let second = fetch_mystery_box_blackbox_at(&http, &dir, onvo_page, &profile_url)
            .await
            .unwrap();
        // Another app name on the same data dir keeps its own xxid, like separate site cookies.
        let _ = fetch_mystery_box_blackbox_at(
            &http,
            &dir,
            "https://app.nio.com/app/community_app_h5/module_10018/lottery_draw/lottery_page",
            &profile_url,
        )
        .await
        .unwrap();

        assert_eq!(first.len(), 26);
        assert_eq!(second.len(), 26);
        let calls = seen.lock().unwrap().clone();
        assert_eq!(calls[0].0, "alps-personalized-marketing-h5");
        assert_eq!(calls[0].2, "https://app.onvo.cn/");
        assert_ne!(calls[0].1, calls[1].1);
        assert_eq!(
            calls[1].1,
            "server-xxid-rolling-value-0001-ABCDEFGHIJKLMNOP"
        );
        assert_eq!(calls[2].0, "community-app-h5");
        assert_ne!(
            calls[2].1, calls[1].1,
            "different app names must not share xxid"
        );

        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(XXID_FILE))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
