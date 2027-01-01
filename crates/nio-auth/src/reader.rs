//! The key with which another program, such as an AI assistant, reads the records. There is none
//! until the owner makes one. It is shown once, and only its hash is kept.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::crypto::write_private_atomic;
use crate::visitors::{hex, random_token};
use crate::web_auth::constant_time_eq;

/// At the top of the data directory. Backups leave it out by this name.
pub const READER_FILE: &str = "reader.json";
/// How often it is written down that the key was used.
const NOTED_MS: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Key {
    hash: String,
    /// Whether it also opens where the car was, and what the owner wrote.
    pub places: bool,
    pub used_at: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Reader {
    file: PathBuf,
    key: Option<Key>,
}

/// Nobody finds a long random key by trying, so a plain hash is enough.
fn hash(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

impl Reader {
    /// A file that cannot be read lets nobody in.
    pub fn open(file: PathBuf) -> Self {
        let saved = std::fs::read(&file).ok();
        let key = saved.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self { file, key }
    }

    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    /// Makes a key and returns it. One from before stops working; what it opened stays the same.
    pub fn turn_on(&mut self) -> Result<String, String> {
        let key = format!("nm_{}", random_token());
        self.keep(Key {
            hash: hash(&key),
            places: self.key.as_ref().is_some_and(|before| before.places),
            used_at: None,
        })?;
        Ok(key)
    }

    pub fn allow_places(&mut self, places: bool) -> Result<(), String> {
        let key = self.key.clone().ok_or("还没有开启")?;
        self.keep(Key { places, ..key })
    }

    pub fn turn_off(&mut self) -> Result<(), String> {
        match std::fs::remove_file(&self.file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("没有关闭成功：{err}"))
            }
            _ => {
                self.key = None;
                Ok(())
            }
        }
    }

    /// What this key opens; `None` for a wrong one.
    pub fn with_key(&mut self, key: &str, now: i64) -> Option<Key> {
        let given = hash(key);
        let known = self.key.clone()?;
        if !constant_time_eq(known.hash.as_bytes(), given.as_bytes()) {
            return None;
        }
        if known.used_at.is_none_or(|at| now - at >= NOTED_MS) {
            let used_at = Some(now);
            // Only shown in the settings, so the answer does not depend on it.
            let _ = self.keep(Key {
                used_at,
                ..known.clone()
            });
        }
        Some(known)
    }

    fn keep(&mut self, key: Key) -> Result<(), String> {
        let bytes = serde_json::to_vec(&key).map_err(|err| err.to_string())?;
        write_private_atomic(&self.file, &bytes).map_err(|err| format!("没有保存成功：{err}"))?;
        self.key = Some(key);
        Ok(())
    }
}
