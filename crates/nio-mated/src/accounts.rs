//! The settings belong to the owner of this installation and not to an account of a car brand, so
//! there is one file for all of them. Only the switches that act in the name of an account are kept
//! apart for each.

use crate::workspace::{env_text, parse_env_file};
use crate::DaemonConfig;
use nio_api::AppState;
use nio_auth::{Brand, SavedLogin};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

/// These sign in, claim and open boxes for one account. An added account starts without them, also
/// when the first one has them on.
pub(crate) const ACCOUNT_KEYS: [&str; 18] = [
    "NIO_CHECKIN_AUTO",
    "NIO_CHECKIN_RANDOM",
    "NIO_RADIO_CHECKIN_AUTO",
    "NIO_WELFARE_AUTO_COMPENSATE",
    "NIO_WELFARE_AUTO_CLAIM",
    "NIO_WELFARE_AUTO_CLAIM_CENTER",
    "NIO_WELFARE_AUTO_BROWSE",
    "NIO_GROUP_BOX_AUTO_RECEIVE",
    "NIO_GROUP_BOX_LINKS",
    "NIO_LANDING_BOX_AUTO_OPEN",
    "NIO_ACTIVITY_AUTO_CHECKIN",
    "NIO_ACTIVITY_IDS",
    "NIO_MYSTERY_BOX_AUTO_OPEN",
    "NIO_MYSTERY_BOX_CHANNEL",
    "NIO_MYSTERY_BOX_BLACKBOX",
    "NIO_MYSTERY_BOX_DEVICE_ID",
    "NIO_ONVO_DAILY_AUTO",
    "NIO_ONVO_AUTO_CLAIM",
];

pub(crate) fn is_account_key(key: &str) -> bool {
    ACCOUNT_KEYS.contains(&key)
}

/// The settings of the owner. The Mac app says where it has them.
pub(crate) fn settings_file(data_dir: &Path) -> PathBuf {
    fixed_file().unwrap_or_else(|| data_dir.join("settings.env"))
}

pub(crate) fn fixed_file() -> Option<PathBuf> {
    let file = std::env::var("NIO_ENV_FILE").ok()?;
    (!file.trim().is_empty()).then(|| PathBuf::from(file))
}

fn switches_file(profiles: &Path, profile: &str) -> PathBuf {
    profiles.join(profile).join("account.env")
}

/// Earlier versions kept the settings with the account that was added first (`first`), in its
/// `config.env`. Takes them over once and gives that account its switches. The old file stays, for
/// whoever goes back to an earlier version.
pub(crate) fn adopt_settings(config: &DaemonConfig, first: Option<&str>) -> Result<(), String> {
    let file = settings_file(&config.data_dir);
    if fixed_file().is_some() || file.exists() {
        return Ok(());
    }
    let profiles = config.data_dir.join("profiles");
    let first = match first {
        Some(first) => first.to_string(),
        // Everybody was signed out: the settings used last.
        None => {
            let found = std::fs::read_dir(&profiles).into_iter().flatten().flatten();
            let found = found.filter_map(|entry| {
                let changed = std::fs::metadata(entry.path().join("config.env")).ok()?;
                Some((
                    changed.modified().ok()?,
                    entry.file_name().into_string().ok()?,
                ))
            });
            match found.max() {
                Some((_, profile)) => profile,
                None => return Ok(()),
            }
        }
    };
    let old = match std::fs::read(profiles.join(&first).join("config.env")) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        old => old.map_err(|err| format!("读不出原来的设置：{err}"))?,
    };
    let failed = |err: nio_auth::AuthError| format!("设置没有搬到新的位置：{err}");
    // Without a login the token in the settings is the account, and its switches stay with it.
    let of_account = |line: &&[u8]| {
        let line = String::from_utf8_lossy(line);
        let key = line.split('=').next().unwrap_or("").trim();
        first != config.profile && is_account_key(key)
    };
    let lines = old.split_inclusive(|byte| *byte == b'\n');
    let (switches, shared): (Vec<_>, Vec<_>) = lines.partition(of_account);
    if first != config.profile {
        // In full, because one from the time when it was not the first account says nothing.
        let own = switches_file(&profiles, &first);
        nio_auth::write_private_atomic(&own, &switches.concat()).map_err(failed)?;
    }
    // Last, because with it the move is done.
    nio_auth::write_private_atomic(&file, &shared.concat()).map_err(failed)
}

/// The switches of one account.
#[derive(Debug, Clone)]
pub(crate) struct Switches {
    pub shared: PathBuf,
    /// `None` without an account.
    pub own: Option<PathBuf>,
    /// Switches in the environment, and those the Mac app starts with, are for the first account.
    pub first: bool,
}

impl Switches {
    pub fn new(shared: PathBuf, profiles: &Path, first: &str, profile: &str) -> Self {
        Self {
            shared,
            own: Some(switches_file(profiles, profile)),
            first: first == profile,
        }
    }

    /// What the settings pages show.
    pub fn saved(&self) -> Map<String, Value> {
        let mut all = parse_env_file(&env_text(&self.shared));
        if let Some(own) = &self.own {
            all.retain(|key, _| self.first || !is_account_key(key));
            let own = parse_env_file(&env_text(own));
            all.extend(own.into_iter().filter(|(key, _)| is_account_key(key)));
        }
        all
    }

    /// What the jobs of this account run with.
    pub fn env(&self) -> BTreeMap<String, String> {
        let mut env = crate::change::job_env(&self.shared);
        if let Some(own) = &self.own {
            env.retain(|key, _| self.first || !is_account_key(key));
            let own = crate::vehicle_alerts::read_env_file(own);
            env.extend(own.into_iter().filter(|(key, _)| is_account_key(key)));
        }
        env
    }

    pub fn save(&self, mut updates: Map<String, Value>) -> Result<(), String> {
        if let Some(own) = &self.own {
            let switches: Map<_, _> = updates
                .iter()
                .filter(|(key, _)| is_account_key(key))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            updates.retain(|key, _| !is_account_key(key));
            if !switches.is_empty() {
                crate::workspace::update_env_file(own, &switches)?;
            }
        }
        if updates.is_empty() {
            return Ok(());
        }
        crate::workspace::update_env_file(&self.shared, &updates)
    }
}

/// The profiles and brands each job took its logins of. A job goes on with them when an account is
/// taken off the list meanwhile, and would bring back what is deleted then.
static AT_WORK: Mutex<Vec<Weak<People>>> = Mutex::new(Vec::new());

type People = Vec<(String, Brand)>;
/// Whoever has this may write about them.
pub(crate) type AtWork = Arc<People>;

/// Whether a job may still write about this person, or about these brands of theirs.
pub(crate) fn at_work(profile: &str, brands: Option<&BTreeSet<&str>>) -> bool {
    let mut jobs = AT_WORK.lock().unwrap_or_else(|err| err.into_inner());
    jobs.retain(|job| job.strong_count() > 0);
    let about = |(own, brand): &(String, Brand)| {
        own == profile && brands.is_none_or(|brands| brands.contains(brand.as_str()))
    };
    jobs.iter()
        .filter_map(Weak::upgrade)
        .any(|job| job.iter().any(about))
}

/// The logins that work, and the car read first.
#[derive(Debug, Clone)]
pub(crate) struct Logins {
    pub all: Vec<SavedLogin>,
    pub shown: SavedLogin,
    /// The profile of the account that was added first, see [`Switches`].
    pub first: String,
    /// To be kept as long as anything is written about them, see [`at_work`].
    pub job: AtWork,
}

impl Logins {
    /// `None` without a login that works.
    pub fn of(state: &AppState) -> Option<Self> {
        let core = state.core.lock().unwrap();
        let shown = core.session.first_working()?;
        let first = core.session.settings_profile();
        let all = core.session.active_logins();
        let job = all.iter().map(|login| (login.profile.clone(), login.brand));
        let job = Arc::new(job.collect());
        let mut jobs = AT_WORK.lock().unwrap_or_else(|err| err.into_inner());
        jobs.retain(|job| job.strong_count() > 0);
        jobs.push(Arc::downgrade(&job));
        Some(Self {
            job,
            all,
            first: first.unwrap_or(&shown.profile).to_string(),
            shown,
        })
    }

    /// `None` also while someone signs in or reads a car.
    pub fn idle(state: &AppState) -> Option<Self> {
        let idle = state.core.lock().unwrap().session.phase == nio_api::Phase::Idle;
        idle.then(|| Self::of(state)).flatten()
    }

    /// The NIO accounts, the shown one first.
    pub fn nio(&self) -> Vec<SavedLogin> {
        self.of_brand(nio_auth::Brand::Nio)
    }

    pub fn of_brand(&self, brand: nio_auth::Brand) -> Vec<SavedLogin> {
        let shown = self.shown.account_key();
        let own = |login: &&SavedLogin| login.brand == brand;
        let mut logins: Vec<_> = self.all.iter().filter(own).cloned().collect();
        logins.sort_by_key(|login| login.account_key() != shown);
        logins
    }
}

/// The profile of the account that was added first.
pub(crate) fn settings_profile(state: &AppState, fallback: &str) -> String {
    let core = state.core.lock().unwrap();
    let profile = core.session.settings_profile();
    profile.unwrap_or(fallback).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_at_work_until_the_last_job_that_took_it_is_done() {
        // An import that began before the account was signed out would bring deleted records back.
        let job: AtWork = Arc::new(vec![("me".into(), Brand::Onvo)]);
        AT_WORK.lock().unwrap().push(Arc::downgrade(&job));
        let still = job.clone();
        drop(job);
        assert!(at_work("me", None) && at_work("me", Some(&BTreeSet::from(["onvo"]))));
        assert!(!at_work("me", Some(&BTreeSet::from(["nio"]))) && !at_work("you", None));
        drop(still);
        assert!(!at_work("me", None));
    }
}
