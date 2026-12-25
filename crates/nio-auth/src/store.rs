use crate::account::SavedAccount;
use crate::crypto::{
    decrypt_docker_raw, decrypt_electron, encrypt_docker_raw, encrypt_electron,
    load_or_create_docker_key, load_or_create_electron_key, write_private_atomic, AuthError,
    AuthResult,
};
use std::fs;
use std::path::{Path, PathBuf};

pub const SESSION_KEY_FILE: &str = "session.key";
pub const ELECTRON_SESSION_FILE: &str = "nio-session.enc";

/// Docker `/data/session.enc` + `/keys/session.key` raw binary store.
pub struct DockerAccountStore {
    file: PathBuf,
    key: [u8; 32],
}

impl DockerAccountStore {
    pub fn open(file: impl Into<PathBuf>, key_file: impl Into<PathBuf>) -> AuthResult<Self> {
        let file = file.into();
        let key_file = key_file.into();
        let key = load_or_create_docker_key(&key_file, file.exists())?;
        Ok(Self { file, key })
    }

    pub fn read(&self) -> AuthResult<Option<SavedAccount>> {
        if !self.file.exists() {
            return Ok(None);
        }
        let raw = fs::read(&self.file)?;
        let plain = decrypt_docker_raw(&raw, &self.key)?;
        serde_json::from_str(&plain)
            .map(Some)
            .map_err(|e| AuthError::Json(e.to_string()))
    }

    pub fn write(&self, account: Option<&SavedAccount>) -> AuthResult<()> {
        match account {
            None => match fs::remove_file(&self.file) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err.into()),
            },
            Some(account) => {
                let plain =
                    serde_json::to_string(account).map_err(|e| AuthError::Json(e.to_string()))?;
                let raw = encrypt_docker_raw(&plain, &self.key)?;
                write_private_atomic(&self.file, &raw)
            }
        }
    }
}

/// Electron `userData/nio-session.enc` JSON v2 envelope + `session.key`.
pub struct ElectronSessionStore {
    file: PathBuf,
    key: [u8; 32],
}

impl ElectronSessionStore {
    pub fn open(user_data: impl AsRef<Path>) -> AuthResult<Self> {
        let dir = user_data.as_ref();
        let file = dir.join(ELECTRON_SESSION_FILE);
        let key_file = dir.join(SESSION_KEY_FILE);
        let key = load_or_create_electron_key(&key_file, file.exists())?;
        Ok(Self { file, key })
    }

    pub fn read(&self) -> AuthResult<Option<String>> {
        if !self.file.exists() {
            return Ok(None);
        }
        let payload = fs::read_to_string(&self.file)?;
        decrypt_electron(&payload, &self.key)
            .map(Some)
            .ok_or(AuthError::Decrypt)
    }

    pub fn write(&self, plain: Option<&str>) -> AuthResult<()> {
        match plain {
            None => match fs::remove_file(&self.file) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(err) => Err(err.into()),
            },
            Some(plain) => {
                let payload = encrypt_electron(plain, &self.key)?;
                write_private_atomic(&self.file, payload.as_bytes())
            }
        }
    }
}
