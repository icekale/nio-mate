//! Per-install synthetic device profile used by the pure-Rust Tongdun Black-Box generator.
//!
//! The old implementation shipped one captured set of encrypted device fields in the public
//! repository, which made every installation look like the same physical device. This module
//! keeps only a random per-install seed on the user's machine and derives all browser-like
//! attributes from it. The seed never leaves the data directory and is never part of the repo.
//!
//! The generated plaintext shapes mirror what `fm.js` (TrustDeviceJs Pro v3.9.3) collects for a
//! desktop Chrome on macOS. Only generic platform strings and the structural schema live in
//! source; identifying values (hashes, ids, screen choice, counts, timings) come from the seed.

use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rand::rngs::{OsRng, StdRng};
use rand::{Rng, RngCore, SeedableRng};
use serde::{Deserialize, Serialize};

/// SDK version marker embedded in `fm.js` configuration (`v` field / `seal(version)` → `w`).
pub const SDK_VERSION_MARKER: &str =
    "tX+xqi72DeehMjgdZRb1Qfc0qUZwzKxkZHZ1OmEaYZX+quJYvC4rnMjMohqNL6cg";
/// `navigator.userAgentData` summary used by a desktop Chrome 131 on macOS.
pub const USER_AGENT_DATA: &str = "0_macOS_Google Chrome_131_Not/A)Brand_24_Chromium_131";
/// `encodeURIComponent("https://www.nio.cn/")`, the page on which the login fingerprint is taken.
pub const LOGIN_PAGE_ENCODED: &str = "https%3A%2F%2Fwww.nio.cn%2F";
const BASE62: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
const BASE32: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
/// (screen width, screen height, inner height) tuples for realistic desktop sizes.
const SCREEN_PRESETS: &[(u32, u32, u32)] = &[
    (1280, 800, 600),
    (1440, 900, 720),
    (1512, 982, 802),
    (1728, 1117, 937),
    (1920, 1080, 900),
    (2560, 1440, 1260),
    (1366, 768, 568),
];
const PROFILE_FILE: &str = "login-device-profile.json";

#[derive(Serialize, Deserialize)]
struct SeedFile {
    version: u8,
    seed: String,
}

/// Stable, seed-derived attributes that make each installation a distinct virtual device.
#[derive(Clone, Debug)]
pub struct DeviceProfile {
    seed: [u8; 32],
    screen_w: u32,
    screen_h: u32,
    inner_h: u32,
    a_num2: u32,
    a_hash1: String,
    a_hash2: String,
    b_hash1: String,
    b_hash2: String,
    b_count: u32,
    b_num3: u32,
    b_num4: u32,
    c_num2: u32,
    c_timing: u32,
    c_hash: String,
    d_hash: String,
    d_bits: String,
    d_count: u32,
    d_num9: u32,
    d_id: String,
    g_id: String,
    g_timing1: String,
    g_timing2: u32,
    e_id: String,
}

/// Plaintext values of the six sealed fields plus the unsealed device id `e`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntheticFields {
    pub a: String,
    pub b: String,
    pub c: String,
    pub d: String,
    pub g: String,
    pub f: String,
    pub e: String,
}

fn hex32(rng: &mut StdRng) -> String {
    (0..32)
        .map(|_| char::from(HEX_LOWER[rng.gen_range(0..HEX_LOWER.len())]))
        .collect()
}

fn base62_string(rng: &mut StdRng, length: usize) -> String {
    (0..length)
        .map(|_| char::from(BASE62[rng.gen_range(0..BASE62.len())]))
        .collect()
}

/// `fm.js`'s `o0OoQ0()`: 127 base62 characters with one backslash inserted at a random position.
fn device_token(rng: &mut StdRng) -> String {
    let mut token = base62_string(rng, 127);
    let position = rng.gen_range(0..=token.len());
    token.insert(position, '\\');
    token
}

fn to_base32(mut value: u64) -> String {
    if value == 0 {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    while value > 0 {
        digits.push(char::from(BASE32[(value % 32) as usize]));
        value /= 32;
    }
    digits.iter().rev().collect()
}

impl DeviceProfile {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let mut rng = StdRng::from_seed(seed);
        let (screen_w, screen_h, inner_h) = SCREEN_PRESETS[rng.gen_range(0..SCREEN_PRESETS.len())];
        let built_ms = 1_735_689_600_000u64 + rng.gen_range(0..55_000_000_000u64);
        let g_id = format!(
            "{}-{}-f{:012x}-{:09}",
            base62_string(&mut rng, 8),
            built_ms,
            rng.gen_range(0..=0xffff_ffff_ffffu64),
            rng.gen_range(0..1_000_000_000u32)
        );
        Self {
            seed,
            screen_w,
            screen_h,
            inner_h,
            a_num2: rng.gen_range(10_000..16_000),
            a_hash1: hex32(&mut rng),
            a_hash2: hex32(&mut rng),
            b_hash1: hex32(&mut rng),
            b_hash2: hex32(&mut rng),
            b_count: rng.gen_range(16..30),
            b_num3: rng.gen_range(300..900),
            b_num4: rng.gen_range(800..2000),
            c_num2: rng.gen_range(100_000..1_000_000),
            c_timing: rng.gen_range(800..2400),
            c_hash: hex32(&mut rng),
            d_hash: hex32(&mut rng),
            d_bits: {
                let mut bits = String::with_capacity(65);
                bits.push('1');
                for _ in 1..65 {
                    bits.push(if rng.gen_bool(0.5) { '1' } else { '0' });
                }
                bits
            },
            d_count: rng.gen_range(16..30),
            d_num9: rng.gen_range(400..900),
            d_id: device_token(&mut rng),
            g_id,
            g_timing1: format!(
                "{}.{:016}",
                rng.gen_range(700..2600),
                rng.gen_range(0..10_000_000_000_000_000u64)
            ),
            g_timing2: rng.gen_range(5_000..20_000),
            e_id: device_token(&mut rng),
        }
    }

    pub fn seed(&self) -> &[u8; 32] {
        &self.seed
    }

    /// Loads the per-install seed from `data_dir/login-device-profile.json` (0600), creating it
    /// with the OS CSPRNG on first use. A corrupt file is replaced with a fresh identity.
    pub fn load_or_create(data_dir: &Path) -> Result<Self, String> {
        let file = data_dir.join(PROFILE_FILE);
        if let Ok(bytes) = std::fs::read(&file) {
            if let Ok(saved) = serde_json::from_slice::<SeedFile>(&bytes) {
                if saved.version == 1 {
                    if let Some(seed) = parse_seed(&saved.seed) {
                        return Ok(Self::from_seed(seed));
                    }
                }
            }
        }
        let mut seed = [0u8; 32];
        OsRng.fill_bytes(&mut seed);
        let profile = Self::from_seed(seed);
        profile.save(data_dir)?;
        Ok(profile)
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        use std::io::Write;
        std::fs::create_dir_all(data_dir).map_err(|err| format!("无法创建设备画像目录: {err}"))?;
        let file = data_dir.join(PROFILE_FILE);
        let content = serde_json::to_string(&SeedFile {
            version: 1,
            seed: self.seed.iter().map(|byte| format!("{byte:02x}")).collect(),
        })
        .map_err(|err| format!("无法序列化设备画像: {err}"))?;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&file)
            .and_then(|mut handle| handle.write_all(content.as_bytes()))
            .map_err(|err| format!("无法保存设备画像: {err}"))?;
        Ok(())
    }

    /// Plaintext values for the collection moment `now_ms` on the login page. All stable
    /// attributes come from the seed; only timestamps and their base32 markers vary per request.
    pub fn synthesized_fields(&self, now_ms: u64) -> SyntheticFields {
        self.synthesized_fields_for_page(now_ms, LOGIN_PAGE_ENCODED)
    }

    /// Same as [`Self::synthesized_fields`], with the page URL reported by field `d` set to the
    /// `encodeURIComponent`-encoded activity/login page the fingerprint is collected for.
    pub fn synthesized_fields_for_page(
        &self,
        now_ms: u64,
        page_url_encoded: &str,
    ) -> SyntheticFields {
        let marker = to_base32(now_ms);
        let screen_w = self.screen_w.to_string();
        let screen_h = self.screen_h.to_string();
        let inner_h = self.inner_h.to_string();

        let a = [
            "15".to_string(),
            screen_w.clone(),
            self.a_num2.to_string(),
            inner_h.clone(),
            screen_w.clone(),
            screen_h.clone(),
            self.a_hash1.clone(),
            "zh-CN,zh".to_string(),
            "1".to_string(),
            "-".to_string(),
            "functiongetoffsetHeight(){[nativecode]}".to_string(),
            self.a_hash2.clone(),
            "-".to_string(),
            "UTF-8".to_string(),
            "-".to_string(),
            USER_AGENT_DATA.to_string(),
            "-".to_string(),
            "zh-CN|Asia/Shanghai".to_string(),
            marker.clone(),
        ]
        .join("^^");

        let b = [
            self.b_hash1.clone(),
            self.b_count.to_string(),
            self.b_hash2.clone(),
            self.b_num3.to_string(),
            "-".to_string(),
            "-".to_string(),
            self.b_num4.to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "[object Window]".to_string(),
            "functioncreateAnalyser(){[nativecode]}".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "8_2_0_1".to_string(),
            "-".to_string(),
            "-".to_string(),
            marker.clone(),
        ]
        .join("^^");

        let c = [
            "-".to_string(),
            "-".to_string(),
            self.c_num2.to_string(),
            "-".to_string(),
            inner_h,
            "8".to_string(),
            now_ms.to_string(),
            screen_h.clone(),
            "true_0_1_Infinity".to_string(),
            "0".to_string(),
            "Webkit-Chrome".to_string(),
            "-".to_string(),
            "-".to_string(),
            self.c_timing.to_string(),
            "-".to_string(),
            self.c_hash.clone(),
            "-".to_string(),
            "{\"b\":\"\"}".to_string(),
            marker.clone(),
        ]
        .join("^^");

        let d = [
            "MacIntel".to_string(),
            "zh-CN".to_string(),
            "-".to_string(),
            screen_h,
            "0".to_string(),
            format!("{}|{}", self.d_hash, self.d_bits),
            "Netscape".to_string(),
            "-".to_string(),
            self.d_count.to_string(),
            self.d_num9.to_string(),
            page_url_encoded.to_string(),
            crate::login::LOGIN_USER_AGENT.to_string(),
            "1".to_string(),
            "-".to_string(),
            "Mozilla".to_string(),
            self.d_id.clone(),
            "10737418240__".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            "-".to_string(),
            marker.clone(),
        ]
        .join("^^");

        let g = [
            "33".to_string(),
            "functiontoString(){[nativecode]}".to_string(),
            "16".to_string(),
            "functionenumerateDevices(){[nativecode]}".to_string(),
            "1".to_string(),
            "8".to_string(),
            "[objectPluginArray]".to_string(),
            self.g_id.clone(),
            "-".to_string(),
            "16".to_string(),
            "functiontoDataURL(){[nativecode]}".to_string(),
            "8".to_string(),
            "functionRTCPeerConnection(){[nativecode]}".to_string(),
            "1".to_string(),
            "-".to_string(),
            "-".to_string(),
            self.g_timing1.clone(),
            "-".to_string(),
            "-".to_string(),
            self.g_timing2.to_string(),
            "-".to_string(),
            marker,
        ]
        .join("^^");

        SyntheticFields {
            a,
            b,
            c,
            d,
            g,
            f: "1^^0^^0^^0^^0^^0".to_string(),
            e: self.e_id.clone(),
        }
    }
}

fn parse_seed(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    if text.len() != 64 {
        return None;
    }
    let mut seed = [0u8; 32];
    for (index, slot) in seed.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_gives_the_same_profile_and_different_seeds_differ() {
        let a = DeviceProfile::from_seed([7u8; 32]);
        let b = DeviceProfile::from_seed([7u8; 32]);
        let c = DeviceProfile::from_seed([8u8; 32]);
        let now = 1_798_280_000_000u64;
        assert_eq!(a.synthesized_fields(now), b.synthesized_fields(now));
        let fa = a.synthesized_fields(now);
        let fc = c.synthesized_fields(now);
        assert_ne!(fa.e, fc.e);
        assert_ne!(fa.d, fc.d);
        assert_ne!(fa.a, fc.a);
        assert_eq!(fa.e.len(), 128);
        assert_eq!(fa.e.chars().filter(|ch| *ch == '\\').count(), 1);
    }

    #[test]
    fn seed_file_is_private_and_reused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nio-profile-{}", nio_auth::random_uuid()));
        let first = DeviceProfile::load_or_create(&dir).unwrap();
        let mode = std::fs::metadata(dir.join(PROFILE_FILE)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        let second = DeviceProfile::load_or_create(&dir).unwrap();
        assert_eq!(first.seed(), second.seed());
        let bytes = std::fs::read(dir.join(PROFILE_FILE)).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains(
            &first
                .seed()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn field_shapes_match_the_desktop_schema() {
        let profile = DeviceProfile::from_seed([42u8; 32]);
        let fields = profile.synthesized_fields(1_798_280_323_629);
        for (name, count) in [
            ("a", 19),
            ("b", 20),
            ("c", 19),
            ("d", 22),
            ("g", 22),
            ("f", 6),
        ] {
            let text = match name {
                "a" => &fields.a,
                "b" => &fields.b,
                "c" => &fields.c,
                "d" => &fields.d,
                "g" => &fields.g,
                _ => &fields.f,
            };
            assert_eq!(text.split("^^").count(), count, "field {name}");
        }
        assert!(fields.d.contains(crate::login::LOGIN_USER_AGENT));
        assert!(fields.d.contains(LOGIN_PAGE_ENCODED));
        assert!(fields.a.contains(USER_AGENT_DATA));
    }
}
