//! The account this installation belongs to. It opens the pages; the accounts of the car brands are
//! only where the data comes from.

use crate::crypto::write_private_atomic;
use crate::visitors::{hex, password_key, random_token};
use crate::web_auth::{constant_time_eq, dash_auth_token};
use crate::{crypto::random_bytes, visitors::clean_name};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// At the top of the data directory. Backups leave it out by this name.
pub const OWNER_FILE: &str = "owner.json";
const MIN_PASSWORD: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    /// Only shown. Empty for one that came from `NIO_WEB_PASSWORD`, until the owner fills it in.
    #[serde(default)]
    name: String,
    salt: String,
    /// The [`password_key`] of the password.
    password: String,
    /// What browsers and apps keep instead of the password.
    token: String,
    /// The [`password_key`] of `NIO_WEB_PASSWORD` at the last start; `None` when it was not set.
    #[serde(default)]
    environment: Option<String>,
}

impl Saved {
    /// Keeps everybody out until `NIO_WEB_PASSWORD` sets a password.
    fn unknown() -> Self {
        Self {
            name: String::new(),
            salt: new_salt(),
            password: random_token(),
            token: random_token(),
            environment: None,
        }
    }
}

/// The default has no file and nobody in it: the Mac app answers only its own Mac.
#[derive(Debug, Default)]
pub struct Owner {
    file: Option<PathBuf>,
    saved: Option<Saved>,
}

pub fn new_salt() -> String {
    hex(&random_bytes::<16>())
}

pub fn check_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD || password.trim().is_empty() {
        return Err(format!("密码至少 {MIN_PASSWORD} 位"));
    }
    Ok(())
}

/// Without a file, for tests. An empty password means nobody.
impl From<&str> for Owner {
    fn from(password: &str) -> Self {
        let mut owner = Self::default();
        owner.follow(password);
        owner
    }
}

impl Owner {
    /// `environment` is `NIO_WEB_PASSWORD`. It creates the account the first time and sets a new
    /// password whenever its value is another one than at the last start, which is the way back in
    /// after forgetting it. The same value again changes nothing, so a password chosen in the pages
    /// survives a restart.
    pub fn open(file: PathBuf, environment: &str) -> Self {
        let unreadable = |err: &dyn std::fmt::Display| {
            eprintln!(
                "[owner] 读取账户失败，请设置 NIO_WEB_PASSWORD 后重新启动，用它作为新密码: {err}"
            );
            Saved::unknown()
        };
        let saved = match std::fs::read(&file) {
            Ok(bytes) => {
                Some(serde_json::from_slice(&bytes).unwrap_or_else(|err| unreadable(&err)))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => Some(unreadable(&err)),
        };
        let mut owner = Self {
            file: Some(file),
            saved,
        };
        owner.follow(environment);
        owner
    }

    fn follow(&mut self, environment: &str) {
        let given = Some(environment).filter(|password| !password.trim().is_empty());
        let first = self.saved.is_none();
        if first && given.is_none() {
            return;
        }
        let mut next = self.saved.clone().unwrap_or_else(Saved::unknown);
        let key = given.map(|password| password_key(password, &next.salt));
        if !first && key == next.environment {
            return;
        }
        if let (Some(key), Some(password)) = (&key, given) {
            next.password = key.clone();
            // Versions before the account made the token from the password. The devices that are
            // signed in keep that one, so an update signs nobody out.
            next.token = if first {
                dash_auth_token(password)
            } else {
                random_token()
            };
        }
        next.environment = key;
        if let Err(err) = self.write(&next) {
            eprintln!("[owner] {err}");
        }
        self.saved = Some(next);
    }

    fn write(&self, saved: &Saved) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(saved).map_err(|err| err.to_string())?;
        write_private_atomic(file, &bytes).map_err(|err| format!("账户没有保存成功：{err}"))
    }

    /// Whether anybody has to sign in at all.
    pub fn exists(&self) -> bool {
        self.saved.is_some()
    }

    pub fn can_be_created(&self) -> bool {
        self.file.is_some() && self.saved.is_none()
    }

    pub fn name(&self) -> &str {
        self.saved.as_ref().map_or("", |saved| &saved.name)
    }

    pub fn salt(&self) -> &str {
        self.saved.as_ref().map_or("", |saved| &saved.salt)
    }

    pub fn token(&self) -> &str {
        self.saved.as_ref().map_or("", |saved| &saved.token)
    }

    /// `key` is the [`password_key`] made with [`Self::salt`].
    pub fn has_key(&self, key: &str) -> bool {
        let saved = self.saved.as_ref();
        saved.is_some_and(|saved| constant_time_eq(saved.password.as_bytes(), key.as_bytes()))
    }

    pub fn has_token(&self, token: &str) -> bool {
        let saved = self.saved.as_ref();
        saved.is_some_and(|saved| constant_time_eq(saved.token.as_bytes(), token.as_bytes()))
    }

    /// `key` is the [`password_key`] of the password made with `salt`.
    pub fn create(&mut self, name: &str, salt: String, key: String) -> Result<(), String> {
        if !self.can_be_created() {
            return Err("账户已经创建过了，请直接登录".to_string());
        }
        let saved = Saved {
            name: clean_name(name)?,
            salt,
            password: key,
            token: random_token(),
            environment: None,
        };
        self.write(&saved)?;
        self.saved = Some(saved);
        Ok(())
    }

    /// A new password comes with a new token, which signs every other device out.
    pub fn change(&mut self, name: &str, key: Option<String>) -> Result<(), String> {
        let mut next = self.saved.clone().ok_or("还没有创建账户")?;
        next.name = clean_name(name)?;
        if let Some(key) = key {
            next.password = key;
            next.token = random_token();
        }
        self.write(&next)?;
        self.saved = Some(next);
        Ok(())
    }
}
