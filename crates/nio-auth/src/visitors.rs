//! People the owner lets in, each with a password of their own. The pages call them family members.

use crate::crypto::{random_bytes, write_private_atomic};
use crate::web_auth::constant_time_eq;
use hmac::Hmac;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeSet;
use std::path::PathBuf;

const ROUNDS: u32 = 100_000;
const MAX_VISITORS: usize = 30;
const MIN_PASSWORD: usize = 6;

/// What somebody may do; each level includes the ones before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Battery, range, doors and windows, without places and trips.
    Status,
    /// Everything about the car, without changing anything.
    All,
    /// Refreshes, checks in and edits records.
    Operate,
    /// Logins, visitors and settings that concern everyone.
    Admin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visitor {
    pub id: String,
    #[serde(flatten)]
    pub rights: Rights,
    password: String,
    /// What the browser keeps instead of the password. A new password comes with a new one, which
    /// signs every device of this visitor out.
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    pub name: String,
    pub level: Level,
    /// `vehicle_key` of each car this visitor sees.
    #[serde(default)]
    pub cars: BTreeSet<String>,
    /// `account_key` of each account whose points, benefits and bills this visitor sees.
    #[serde(default)]
    pub accounts: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// One for all, so that a password is derived once and not once per visitor.
    salt: String,
    visitors: Vec<Visitor>,
}

#[derive(Debug, Default)]
pub struct Visitors {
    file: PathBuf,
    saved: Saved,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn random_token() -> String {
    hex(&random_bytes::<32>())
}

pub(crate) fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().take(20).collect();
    match name.is_empty() {
        true => Err("请填写名字".to_string()),
        false => Ok(name),
    }
}

/// Takes tens of milliseconds on purpose, so call it off the async threads.
pub fn password_key(password: &str, salt: &str) -> String {
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), ROUNDS, &mut key)
        .expect("hmac accepts any key");
    hex(&key)
}

impl Visitors {
    /// Nobody gets in with a file that cannot be read.
    pub fn open(file: PathBuf) -> Self {
        let mut saved = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|err| {
                eprintln!("[visitors] 读取家庭成员失败，他们暂时不能登录: {err}");
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        if saved.salt.is_empty() {
            saved.salt = hex(&random_bytes::<16>());
        }
        Self { file, saved }
    }

    pub fn list(&self) -> &[Visitor] {
        &self.saved.visitors
    }

    pub fn salt(&self) -> &str {
        &self.saved.salt
    }

    pub fn with_token(&self, token: &str) -> Option<&Visitor> {
        let same =
            |visitor: &&Visitor| constant_time_eq(visitor.token.as_bytes(), token.as_bytes());
        self.list().iter().find(same)
    }

    pub fn with_key(&self, key: &str) -> Option<&Visitor> {
        let same =
            |visitor: &&Visitor| constant_time_eq(visitor.password.as_bytes(), key.as_bytes());
        self.list().iter().find(same)
    }

    fn save(&mut self, visitors: Vec<Visitor>) -> Result<(), String> {
        let salt = self.saved.salt.clone();
        let saved = Saved { salt, visitors };
        let bytes = serde_json::to_vec(&saved).map_err(|err| err.to_string())?;
        write_private_atomic(&self.file, &bytes).map_err(|err| format!("保存失败：{err}"))?;
        self.saved = saved;
        Ok(())
    }

    /// What can be said about a form without comparing its password to others.
    pub fn check(rights: &Rights, password: Option<&str>) -> Result<(), String> {
        clean_name(&rights.name)?;
        if rights.level < Level::Admin && rights.cars.is_empty() {
            return Err("请至少勾选一辆车".to_string());
        }
        match password {
            Some(new) if new.chars().count() < MIN_PASSWORD || new.trim().is_empty() => {
                Err(format!("密码至少 {MIN_PASSWORD} 位"))
            }
            _ => Ok(()),
        }
    }

    /// Adds a visitor, or changes the one with this id. `password` is the new one with its
    /// [`password_key`]; `None` keeps the old one.
    pub fn put(
        &mut self,
        id: Option<&str>,
        mut rights: Rights,
        password: Option<(&str, &str)>,
    ) -> Result<(), String> {
        Self::check(&rights, password.map(|(password, _)| password))?;
        rights.name = clean_name(&rights.name)?;
        if let Some((_, key)) = password {
            let taken = self
                .with_key(key)
                .is_some_and(|other| Some(other.id.as_str()) != id);
            if taken {
                return Err("这个密码已经有人在用，请换一个".to_string());
            }
        }
        let mut visitors = self.saved.visitors.clone();
        match id {
            Some(id) => {
                let visitor = visitors.iter_mut().find(|visitor| visitor.id == id);
                let visitor = visitor.ok_or("这位家庭成员已经删除")?;
                visitor.rights = rights;
                if let Some((_, key)) = password {
                    visitor.password = key.to_string();
                    visitor.token = random_token();
                }
            }
            None => {
                let (_, key) = password.ok_or("请填写密码")?;
                if visitors.len() >= MAX_VISITORS {
                    return Err(format!("最多 {MAX_VISITORS} 位家庭成员"));
                }
                visitors.push(Visitor {
                    id: hex(&random_bytes::<8>()),
                    rights,
                    password: key.to_string(),
                    token: random_token(),
                });
            }
        }
        self.save(visitors)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let mut visitors = self.saved.visitors.clone();
        visitors.retain(|visitor| visitor.id != id);
        self.save(visitors)
    }
}
