use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub const KEY_LEN: usize = 32;
pub const IV_LEN: usize = 12;
pub const TAG_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthError {
    InvalidKeyLength,
    MissingKey,
    CorruptKey,
    Io(String),
    Decrypt,
    Json(String),
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidKeyLength => write!(f, "无效的会话密钥"),
            Self::MissingKey => write!(f, "会话密钥缺失"),
            Self::CorruptKey => write!(f, "会话密钥损坏"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Decrypt => write!(f, "会话解密失败"),
            Self::Json(e) => write!(f, "会话解析失败: {e}"),
        }
    }
}

impl std::error::Error for AuthError {}

impl From<std::io::Error> for AuthError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

pub type AuthResult<T> = Result<T, AuthError>;

pub fn random_bytes<const N: usize>() -> [u8; N] {
    use rand::RngCore;
    let mut out = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut out);
    out
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    BASE64.decode(text).ok()
}

fn cipher(key: &[u8; KEY_LEN]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key).expect("32-byte key")
}

pub fn seal(key: &[u8; KEY_LEN], iv: &[u8; IV_LEN], plain: &[u8]) -> AuthResult<Vec<u8>> {
    let out = cipher(key)
        .encrypt(Nonce::from_slice(iv), plain)
        .map_err(|_| AuthError::Decrypt)?;
    if out.len() < TAG_LEN {
        return Err(AuthError::Decrypt);
    }
    Ok(out)
}

pub fn open(key: &[u8; KEY_LEN], iv: &[u8], body: &[u8]) -> AuthResult<Vec<u8>> {
    if iv.len() != IV_LEN || body.len() < TAG_LEN {
        return Err(AuthError::Decrypt);
    }
    cipher(key)
        .decrypt(Nonce::from_slice(iv), body)
        .map_err(|_| AuthError::Decrypt)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ElectronEnvelope {
    pub v: u32,
    pub alg: String,
    pub iv: String,
    pub tag: String,
    pub data: String,
}

/// Encrypt with a caller-supplied IV (fixed vectors / tests). Returns ciphertext || tag bytes.
pub fn seal_electron_bytes(
    key: &[u8; KEY_LEN],
    iv: &[u8; IV_LEN],
    plain: &str,
) -> AuthResult<Vec<u8>> {
    seal(key, iv, plain.as_bytes())
}

pub fn encrypt_electron(plain: &str, key: &[u8; KEY_LEN]) -> AuthResult<String> {
    encrypt_electron_with_iv(plain, key, &random_bytes::<IV_LEN>())
}

pub fn encrypt_electron_with_iv(
    plain: &str,
    key: &[u8; KEY_LEN],
    iv: &[u8; IV_LEN],
) -> AuthResult<String> {
    let body = seal(key, iv, plain.as_bytes())?;
    let (data, tag) = body.split_at(body.len() - TAG_LEN);
    let envelope = ElectronEnvelope {
        v: 2,
        alg: "aes-256-gcm".to_string(),
        iv: BASE64.encode(iv),
        tag: BASE64.encode(tag),
        data: BASE64.encode(data),
    };
    serde_json::to_string(&envelope).map_err(|e| AuthError::Json(e.to_string()))
}

pub fn decrypt_electron(payload: &str, key: &[u8; KEY_LEN]) -> Option<String> {
    let envelope: ElectronEnvelope = serde_json::from_str(payload).ok()?;
    if envelope.v != 2 || envelope.alg != "aes-256-gcm" {
        return None;
    }
    let iv = BASE64.decode(envelope.iv).ok()?;
    let tag = BASE64.decode(envelope.tag).ok()?;
    let data = BASE64.decode(envelope.data).ok()?;
    if iv.len() != IV_LEN || tag.len() != TAG_LEN {
        return None;
    }
    let mut body = data;
    body.extend_from_slice(&tag);
    let plain = open(key, &iv, &body).ok()?;
    String::from_utf8(plain).ok()
}

/// Docker raw layout: iv(12) | tag(16) | ciphertext.
pub fn encrypt_docker_raw(plain: &str, key: &[u8; KEY_LEN]) -> AuthResult<Vec<u8>> {
    encrypt_docker_raw_with_iv(plain, key, &random_bytes::<IV_LEN>())
}

pub fn encrypt_docker_raw_with_iv(
    plain: &str,
    key: &[u8; KEY_LEN],
    iv: &[u8; IV_LEN],
) -> AuthResult<Vec<u8>> {
    let body = seal(key, iv, plain.as_bytes())?;
    let (data, tag) = body.split_at(body.len() - TAG_LEN);
    let mut raw = Vec::with_capacity(IV_LEN + TAG_LEN + data.len());
    raw.extend_from_slice(iv);
    raw.extend_from_slice(tag);
    raw.extend_from_slice(data);
    Ok(raw)
}

pub fn decrypt_docker_raw(raw: &[u8], key: &[u8; KEY_LEN]) -> AuthResult<String> {
    if raw.len() < IV_LEN + TAG_LEN {
        return Err(AuthError::Decrypt);
    }
    let (iv, rest) = raw.split_at(IV_LEN);
    let (tag, data) = rest.split_at(TAG_LEN);
    let mut body = data.to_vec();
    body.extend_from_slice(tag);
    let plain = open(key, iv, &body)?;
    String::from_utf8(plain).map_err(|_| AuthError::Decrypt)
}

fn write_key_new(path: &Path, bytes: &[u8]) -> AuthResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    restrict_file(path);
    Ok(())
}

fn restrict_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Electron key: base64 text (trimmed), 32 decoded bytes.
/// Existing ciphertext requires a usable key; never recreate or overwrite it.
pub fn load_or_create_electron_key(
    key_file: &Path,
    ciphertext_exists: bool,
) -> AuthResult<[u8; KEY_LEN]> {
    match fs::read_to_string(key_file) {
        Ok(text) => {
            let decoded = BASE64
                .decode(text.trim())
                .map_err(|_| AuthError::CorruptKey)?;
            let key: [u8; KEY_LEN] = decoded.try_into().map_err(|_| AuthError::CorruptKey)?;
            restrict_file(key_file);
            Ok(key)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if ciphertext_exists {
                return Err(AuthError::MissingKey);
            }
            let key = random_bytes::<KEY_LEN>();
            write_key_new(key_file, BASE64.encode(key).as_bytes())?;
            Ok(key)
        }
        Err(err) => Err(err.into()),
    }
}

/// Docker key: raw 32 bytes, no base64 and no trim.
pub fn load_or_create_docker_key(
    key_file: &Path,
    ciphertext_exists: bool,
) -> AuthResult<[u8; KEY_LEN]> {
    match fs::read(key_file) {
        Ok(bytes) => {
            if bytes.len() != KEY_LEN {
                return Err(AuthError::InvalidKeyLength);
            }
            Ok(bytes.try_into().expect("length checked"))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if ciphertext_exists {
                return Err(AuthError::MissingKey);
            }
            let key = random_bytes::<KEY_LEN>();
            write_key_new(key_file, &key)?;
            Ok(key)
        }
        Err(err) => Err(err.into()),
    }
}

/// Atomic private write: temp file 0600, fsync, rename over target.
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> AuthResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let temp = {
        let mut name = path.as_os_str().to_os_string();
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        name.push(format!(".{}.{seq}.tmp", std::process::id()));
        std::path::PathBuf::from(name)
    };
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    restrict_file(&temp);
    fs::rename(&temp, path)?;
    Ok(())
}
