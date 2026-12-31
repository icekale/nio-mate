//! What NIO calls the software versions of a car, when it released them, what it announced about
//! them, and what the owner wrote down instead.

use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use nio_core::{running_version, SoftwareUpdateRecord};

use crate::{Result, Store, StoreError};

const DOCUMENT: &str = "releases";
/// Kept with the global settings: cars on the same release share one note.
const NOTES: &str = "release_notes";
/// Kept beside them: what NIO announced about a release.
const ANNOUNCEMENTS: &str = "release_announcements";
const LOOK_AGAIN_MS: i64 = nio_core::DAY_MS;
/// NIO announces a release within days. Later it hardly ever does.
const RECENT_MS: i64 = 30 * nio_core::DAY_MS;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Announcement {
    /// `None` when NIO had not announced the release.
    note: Option<ReleaseNote>,
    at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// `Cedar 2.0.0`; `None` until NIO was asked.
    pub name: Option<String>,
    pub released_at: Option<i64>,
    /// What the owner wrote, otherwise what NIO announced.
    pub note: Option<ReleaseNote>,
    pub note_by_nio: bool,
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

/// A version that is not installed yet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComingVersion {
    pub version: String,
    #[serde(flatten)]
    pub release: Release,
    /// One of `nio_core::UPDATE_STEPS`.
    pub step: Option<i64>,
    /// How much is downloaded or installed.
    pub percent: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoftwareHistory {
    pub coming: Option<ComingVersion>,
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

/// What a snapshot says about the software of the car.
const FOTA: &str =
    "CASE WHEN json_valid(json) THEN json_extract(json, '$.data.status.fota_status') END";

fn parse_fota(text: Option<String>) -> Value {
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn said<'a>(fota: &'a Value, key: &str) -> Option<&'a str> {
    let value = fota[key].as_str().map(str::trim);
    value.filter(|value| !value.is_empty())
}

fn running(fota: &Value) -> Option<&str> {
    let step = fota["fota_status"].as_f64();
    running_version(
        step,
        said(fota, "current_version"),
        said(fota, "last_version"),
    )
}

impl Store {
    fn latest_fota(&self, profile: &str, vehicle_id: &str) -> Result<Value> {
        let sql = format!(
            "SELECT {FOTA} FROM vehicle_snapshots WHERE profile = ?1 AND vehicle_id = ?2
             ORDER BY sampled_at DESC LIMIT 1"
        );
        let text = self
            .conn
            .query_row(&sql, params![profile, vehicle_id], |row| row.get(0))
            .optional()?;
        Ok(parse_fota(text.flatten()))
    }

    /// Earlier versions of this app took the day a download started for the day the version was
    /// installed. Gives the samples up to the last one still waiting the version the car ran until
    /// then. Returns the number of samples corrected; the updates have to be derived again.
    pub fn correct_install_times(&self) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let updates = {
            let mut stmt =
                tx.prepare("SELECT profile, vehicle_id, version, start_at FROM software_updates")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<(String, String, String, i64)>>>()?
        };
        let mut corrected = 0;
        {
            // Snapshots are thinned out after a week, so not every sample still has its own.
            let mut snapshots = tx.prepare(&format!(
                "SELECT sampled_at, {FOTA} FROM vehicle_snapshots
                 WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at >= ?3 ORDER BY sampled_at"
            ))?;
            let mut correct = tx.prepare(
                "UPDATE positions SET software_version = ?5
                 WHERE profile = ?1 AND vehicle_id = ?2 AND sampled_at BETWEEN ?3 AND ?4
                   AND trim(software_version) = ?6",
            )?;
            for (profile, vehicle_id, version, start_at) in updates {
                let mut waiting = None;
                let mut rows = snapshots.query(params![profile, vehicle_id, start_at])?;
                while let Some(row) = rows.next()? {
                    let fota = parse_fota(row.get(1)?);
                    let Some(named) = said(&fota, "current_version") else {
                        continue;
                    };
                    let before = running(&fota).filter(|before| *before != version);
                    let Some(before) = before.filter(|_| named == version) else {
                        break;
                    };
                    waiting = Some((row.get::<_, i64>(0)?, before.to_string()));
                }
                if let Some((until, before)) = waiting {
                    corrected += correct.execute(params![
                        profile, vehicle_id, start_at, until, before, version
                    ])?;
                }
            }
        }
        tx.commit()?;
        Ok(corrected)
    }

    fn saved_releases(&self, profile: &str, vehicle_id: &str) -> Result<Vec<SavedRelease>> {
        let saved = self.read_document(profile, vehicle_id, DOCUMENT)?;
        Ok(saved
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default())
    }

    /// Something about every release, by its name.
    fn by_release<T: DeserializeOwned>(&self, key: &str) -> Result<BTreeMap<String, T>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM global_settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    fn save_by_release<T: Serialize>(
        &self,
        key: &str,
        value: &BTreeMap<String, T>,
        now: i64,
    ) -> Result<()> {
        let text = serde_json::to_string(value).unwrap_or_default();
        self.conn.execute(
            "INSERT INTO global_settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, text, now],
        )?;
        Ok(())
    }

    /// The names of the releases of these cars to look for an announcement about: a recent
    /// release every day, an older one every 30 days.
    pub fn unannounced_releases(
        &self,
        profile: &str,
        cars: &[String],
        now: i64,
    ) -> Result<Vec<String>> {
        let known: BTreeMap<String, Announcement> = self.by_release(ANNOUNCEMENTS)?;
        let mut names = Vec::new();
        for car in cars {
            for release in self.saved_releases(&self.keeper(profile, car)?, car)? {
                let recent = release.released_at.is_some_and(|at| now - at < RECENT_MS);
                let pause = if recent { LOOK_AGAIN_MS } else { RECENT_MS };
                let Some(name) = release.name else { continue };
                let due = known
                    .get(&name)
                    .is_none_or(|entry| entry.note.is_none() && now - entry.at >= pause);
                if due && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        Ok(names)
    }

    pub fn save_announcement(&self, name: &str, note: Option<ReleaseNote>, now: i64) -> Result<()> {
        let mut known: BTreeMap<String, Announcement> = self.by_release(ANNOUNCEMENTS)?;
        known.insert(name.to_string(), Announcement { note, at: now });
        self.save_by_release(ANNOUNCEMENTS, &known, now)
    }

    /// The current and the previous version of the car, unless NIO already answered about them.
    pub fn unknown_releases(
        &self,
        profile: &str,
        vehicle_id: &str,
        now: i64,
    ) -> Result<Vec<Package>> {
        let fota = self.latest_fota(profile, vehicle_id)?;
        let saved = self.saved_releases(profile, vehicle_id)?;
        let text = |key: &str| said(&fota, key).map(str::to_string);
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
        let notes: BTreeMap<String, ReleaseNote> = self.by_release(NOTES)?;
        let announced: BTreeMap<String, Announcement> = self.by_release(ANNOUNCEMENTS)?;
        let release = |version: &str| {
            let known = saved.iter().find(|entry| entry.version == version);
            let name = known.and_then(|entry| entry.name.clone());
            // A note may have been written before the name was known.
            let note = name.as_ref().and_then(|name| notes.get(name));
            let own = note.or_else(|| notes.get(version));
            let by_nio = name.as_ref().and_then(|name| announced.get(name));
            let by_nio = by_nio.and_then(|entry| entry.note.as_ref());
            Release {
                note: own.or(by_nio).cloned(),
                note_by_nio: own.is_none() && by_nio.is_some(),
                name,
                released_at: known.and_then(|entry| entry.released_at),
            }
        };
        let updates = self.list_software_updates(profile, vehicle_id, None)?;
        let fota = self.latest_fota(profile, vehicle_id)?;
        let newest = said(&fota, "current_version").filter(|named| running(&fota) != Some(*named));
        let coming = newest.map(|version| {
            let step = fota["fota_status"].as_f64().map(|step| step as i64);
            ComingVersion {
                version: version.to_string(),
                release: release(version),
                step,
                percent: match step {
                    Some(7) => fota["download_percent"].as_f64(),
                    // Counted in thousandths.
                    Some(4) => fota["flash_progress"].as_f64().map(|done| done / 10.0),
                    _ => None,
                },
            }
        });
        let mut earlier: Vec<_> = saved
            .iter()
            .filter(|entry| entry.name.is_some())
            .filter(|entry| {
                coming
                    .as_ref()
                    .is_none_or(|next| next.version != entry.version)
            })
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
            coming,
            updates: updates.collect(),
            earlier,
        })
    }

    /// Keeps the note for every car on this release. An empty one is deleted, which brings back
    /// what NIO announced.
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
        let coming = history.coming.into_iter();
        let Some((_, release)) = updates
            .map(|entry| (entry.update.version, entry.release))
            .chain(earlier.map(|entry| (entry.version, entry.release)))
            .chain(coming.map(|entry| (entry.version, entry.release)))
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
        let mut notes: BTreeMap<String, ReleaseNote> = self.by_release(NOTES)?;
        notes.remove(version);
        let key = release.name.unwrap_or_else(|| version.to_string());
        if note.text.is_empty() && note.link.is_empty() {
            notes.remove(&key);
        } else {
            notes.insert(key, note);
        }
        self.save_by_release(NOTES, &notes, now)
    }
}
