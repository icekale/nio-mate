use crate::account::SavedAccount;
use crate::crypto::{
    decrypt_docker_raw, decrypt_electron, encrypt_docker_raw, encrypt_electron,
    load_or_create_docker_key, load_or_create_electron_key, write_private_atomic, AuthError,
    AuthResult,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const SESSION_KEY_FILE: &str = "session.key";
pub const ELECTRON_SESSION_FILE: &str = "nio-session.enc";

/// Every saved login. The first one is written where older versions keep their only login, so they
/// can still open the file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedAccounts {
    #[serde(flatten)]
    first: Option<SavedAccount>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    others: Vec<SavedAccount>,
    /// `account_key` of the login whose car is shown first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// The profile of the account that was added first. Versions before `settings.env` keep the
    /// settings of all accounts with it. It stays the same when that account goes while others are
    /// left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
}

impl SavedAccounts {
    pub fn new(accounts: &[SavedAccount], current: Option<String>) -> Self {
        let mut accounts = accounts.iter().cloned();
        Self {
            first: accounts.next(),
            others: accounts.collect(),
            current,
            settings: None,
        }
    }

    pub fn into_accounts(self) -> Vec<SavedAccount> {
        self.first.into_iter().chain(self.others).collect()
    }
}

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

    fn plain(&self) -> AuthResult<Option<String>> {
        if !self.file.exists() {
            return Ok(None);
        }
        let raw = fs::read(&self.file)?;
        decrypt_docker_raw(&raw, &self.key).map(Some)
    }

    /// The first login.
    pub fn read(&self) -> AuthResult<Option<SavedAccount>> {
        let Some(plain) = self.plain()? else {
            return Ok(None);
        };
        serde_json::from_str(&plain)
            .map(Some)
            .map_err(|e| AuthError::Json(e.to_string()))
    }

    pub fn read_all(&self) -> AuthResult<SavedAccounts> {
        let Some(plain) = self.plain()? else {
            return Ok(SavedAccounts::default());
        };
        // Read as a login first: a damaged file must be an error and not look like no login.
        let json = |e: serde_json::Error| AuthError::Json(e.to_string());
        serde_json::from_str::<SavedAccount>(&plain).map_err(json)?;
        serde_json::from_str(&plain).map_err(json)
    }

    pub fn write(&self, account: Option<&SavedAccount>) -> AuthResult<()> {
        let accounts: Vec<_> = account.into_iter().cloned().collect();
        self.write_all(&SavedAccounts::new(&accounts, None))
    }

    pub fn write_all(&self, accounts: &SavedAccounts) -> AuthResult<()> {
        if accounts.first.is_none() {
            return match fs::remove_file(&self.file) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
                _ => Ok(()),
            };
        }
        let plain = serde_json::to_string(accounts).map_err(|e| AuthError::Json(e.to_string()))?;
        let raw = encrypt_docker_raw(&plain, &self.key)?;
        write_private_atomic(&self.file, &raw)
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
