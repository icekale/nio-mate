//! What NIO calls the software versions of a car, when it released them, and what the owner wrote
//! down about them. The text of NIO's own release notes is only served to its app.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use nio_core::SoftwareUpdateRecord;

use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "releases";
/// Kept with the global settings: cars on the same release share one note.
const NOTES: &str = "release_notes";
const LOOK_AGAIN_MS: i64 = nio_core::DAY_MS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedRelease {
    version: String,
    /// `None` when NIO did not know the version.
    name: Option<String>,
    released_at: Option<i64>,
    at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseNote {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// `Cedar 2.0.0`; `None` until NIO was asked.
    pub name: Option<String>,
    pub released_at: Option<i64>,
    pub note: Option<ReleaseNote>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdateDetail {
    #[serde(flatten)]
    pub update: SoftwareUpdateRecord,
    #[serde(flatten)]
    pub release: Release,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EarlierVersion {
    pub version: String,
    #[serde(flatten)]
    pub release: Release,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoftwareHistory {
    pub updates: Vec<UpdateDetail>,
    /// Versions the car had before its first sample, newest first.
    pub earlier: Vec<EarlierVersion>,
}

/// Which package to ask NIO about.
#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub version: String,
    pub part_no: String,
}

impl Store {
    fn saved_releases(&self, profile: &str, vehicle_id: &str) -> Result<Vec<SavedRelease>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    fn release_notes(&self) -> Result<BTreeMap<String, ReleaseNote>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM global_settings WHERE key = ?1",
                [NOTES],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    /// The current and the previous version of the car, unless NIO already answered about them.
    pub fn unknown_releases(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<Package>> {
        let fota: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT CASE WHEN json_valid(json)
                    THEN json_extract(json, '$.data.status.fota_status') END
                 FROM vehicle_snapshots WHERE profile = ?1 AND vehicle_id = ?2
                 ORDER BY sampled_at DESC LIMIT 1",
                params![profile, vehicle_id],
                |row| row.get(0),
            )
            .optional()?;
        let fota: Value = fota
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let saved = self.saved_releases(profile, vehicle_id)?;
        let text = |key: &str| {
            let value = fota[key].as_str().map(str::trim);
            value.filter(|value| !value.is_empty()).map(str::to_string)
        };
        let packages = ["current", "last"].into_iter().filter_map(|which| {
            Some(Package {
                version: text(&format!("{which}_version"))?,
                part_no: text(&format!("{which}_part_no"))?,
            })
        });
        Ok(packages
            .filter(|package| {
                saved
                    .iter()
                    .find(|entry| entry.version == package.version)
                    .is_none_or(|entry| entry.name.is_none() && now - entry.at >= LOOK_AGAIN_MS)
            })
            .collect())
    }

    /// What NIO answered: the name and when it was released, or `None` for an unknown version.
    pub fn save_release(
        &self,
        profile: &str,
        vehicle_id: &str,
        version: &str,
        found: Option<(String, Option<i64>)>,
        now: i64,
    ) -> Result<()> {
        let mut saved = self.saved_releases(profile, vehicle_id)?;
        saved.retain(|entry| entry.version != version);
        let (name, released_at) = found.map_or((None, None), |(name, at)| (Some(name), at));
        saved.push(SavedRelease {
            version: version.to_string(),
            name,
            released_at,
            at: now,
        });
        let value = serde_json::to_value(&saved).unwrap_or_default();
        self.write_document(profile, vehicle_id, DOCUMENT, Some(&value), now)
    }

    pub fn software_history(&self, profile: &str, vehicle_id: &str) -> Result<SoftwareHistory> {
        let saved = self.saved_releases(profile, vehicle_id)?;
        let notes = self.release_notes()?;
        let release = |version: &str| {
            let known = saved.iter().find(|entry| entry.version == version);
            let name = known.and_then(|entry| entry.name.clone());
            // A note may have been written before the name was known.
            let note = name.as_ref().and_then(|name| notes.get(name));
            Release {
                note: note.or_else(|| notes.get(version)).cloned(),
                name,
                released_at: known.and_then(|entry| entry.released_at),
            }
        };
        let updates = self.list_software_updates(profile, vehicle_id, None)?;
        let mut earlier: Vec<_> = saved
            .iter()
            .filter(|entry| entry.name.is_some())
            .filter(|entry| updates.iter().all(|update| update.version != entry.version))
            .map(|entry| EarlierVersion {
                version: entry.version.clone(),
                release: release(&entry.version),
            })
            .collect();
        earlier.sort_by_key(|entry| std::cmp::Reverse(entry.release.released_at));
        let updates = updates.into_iter().map(|update| UpdateDetail {
            release: release(&update.version),
            update,
        });
        Ok(SoftwareHistory {
            updates: updates.collect(),
            earlier,
        })
    }

    /// Keeps the note for every car on this release; an empty one is deleted.
    pub fn save_release_note(
        &self,
        profile: &str,
        vehicle_id: &str,
        version: &str,
        note: ReleaseNote,
        now: i64,
    ) -> Result<()> {
        let invalid = |message: &str| Err(StoreError::Invalid(message.to_string()));
        let history = self.software_history(profile, vehicle_id)?;
        let updates = history.updates.into_iter();
        let earlier = history.earlier.into_iter();
        let Some((_, release)) = updates
            .map(|entry| (entry.update.version, entry.release))
            .chain(earlier.map(|entry| (entry.version, entry.release)))
            .find(|(known, _)| known == version)
        else {
            return invalid("这辆车没有这个版本");
        };
        let note = ReleaseNote {
            text: note.text.trim().to_string(),
            link: note.link.trim().to_string(),
        };
        if note.text.chars().count() > 20_000 {
            return invalid("更新内容太长，最多 20000 字");
        }
        let web = note.link.starts_with("https://") || note.link.starts_with("http://");
        let odd = |c: char| c.is_whitespace() || c.is_control();
        if !note.link.is_empty() && (!web || note.link.len() > 1000 || note.link.contains(odd)) {
            return invalid("链接无效，请填写 http 或 https 开头的网址");
        }
        let mut notes = self.release_notes()?;
        notes.remove(version);
        let key = release.name.unwrap_or_else(|| version.to_string());
        if note.text.is_empty() && note.link.is_empty() {
            notes.remove(&key);
        } else {
            notes.insert(key, note);
        }
        let text = serde_json::to_string(&notes).unwrap_or_default();
        self.conn.execute(
            "INSERT INTO global_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![NOTES, text, now],
        )?;
        Ok(())
    }
}
