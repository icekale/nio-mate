//! Settings when several accounts are signed in: one `config.env` for all of them, and the switches
//! that act in the name of an account apart for each.

use crate::workspace::{env_text, parse_env_file};
use nio_api::AppState;
use nio_auth::SavedLogin;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

/// Where one account keeps its switches. The account whose `config.env` all share has them there.
#[derive(Debug, Clone)]
pub(crate) struct Switches {
    pub shared: PathBuf,
    /// `None`: they are in the shared file.
    pub own: Option<PathBuf>,
}

impl Switches {
    pub fn new(shared: PathBuf, profiles: &Path, settings: &str, profile: &str) -> Self {
        let own = profiles.join(profile).join("account.env");
        Self {
            shared,
            own: (settings != profile).then_some(own),
        }
    }

    /// What the settings pages show.
    pub fn saved(&self) -> Map<String, Value> {
        let mut all = parse_env_file(&env_text(&self.shared));
        if let Some(own) = &self.own {
            all.retain(|key, _| !is_account_key(key));
            let own = parse_env_file(&env_text(own));
            all.extend(own.into_iter().filter(|(key, _)| is_account_key(key)));
        }
        all
    }

    /// What the jobs of this account run with.
    pub fn env(&self) -> BTreeMap<String, String> {
        let mut env = crate::change::job_env(&self.shared);
        if let Some(own) = &self.own {
            env.retain(|key, _| !is_account_key(key));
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

/// The logins that work, the profile whose settings they share, and the car read first.
#[derive(Debug, Clone)]
pub(crate) struct Logins {
    pub all: Vec<SavedLogin>,
    pub shown: SavedLogin,
    pub settings: String,
}

impl Logins {
    /// `None` without a login that works.
    pub fn of(state: &AppState) -> Option<Self> {
        let core = state.core.lock().unwrap();
        let shown = core.session.first_working()?;
        let settings = core.session.settings_profile();
        Some(Self {
            all: core.session.active_logins(),
            settings: settings.unwrap_or(&shown.profile).to_string(),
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

/// The profile whose settings apply right now.
pub(crate) fn settings_profile(state: &AppState, fallback: &str) -> String {
    let core = state.core.lock().unwrap();
    let profile = core.session.settings_profile();
    profile.unwrap_or(fallback).to_string()
}
