use crate::session::{derive_profile, random_device_id, Brand, NioCar, SavedLogin, WebLogin};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const MINUTE: i64 = 60_000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AccountResult {
    Initial,
    Rotated,
    Extended,
    Unchanged,
    Retry,
    Reauth,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SiteLogin {
    pub login: WebLogin,
    pub state: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedAccount {
    pub login: SavedLogin,
    pub state: Value,
    #[serde(default, deserialize_with = "crate::session::optional_whole_ms")]
    pub checked_at: Option<i64>,
    #[serde(default, deserialize_with = "crate::session::optional_whole_ms")]
    pub rotated_at: Option<i64>,
    #[serde(default, deserialize_with = "crate::session::optional_whole_ms")]
    pub extended_at: Option<i64>,
    #[serde(deserialize_with = "crate::session::whole_ms")]
    pub next_at: i64,
    pub result: AccountResult,
    /// What the owner calls this account, for example "家人".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Cars that are ordered but not delivered; NIO shows nothing else about them yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ordered: Vec<String>,
    /// Since when NIO's list lacks a car that is kept here, by car, see `actions.rs`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub missing_cars: BTreeMap<String, i64>,
    /// Since when the owner does not want it to be read any more. `result` is `Reauth` then too, so
    /// that versions that do not know this treat it as a login that has ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unbound_at: Option<i64>,
}

impl SavedAccount {
    pub fn unbound(&self) -> bool {
        self.unbound_at.is_some()
    }

    /// Forgets everything that opens this account at the brand. Its name and its cars stay, because
    /// the records belong to them and can still be looked at.
    pub fn unbind(&mut self, now: i64) {
        let login = &mut self.login;
        login.token.clear();
        login.user_id.clear();
        login.device_id.clear();
        login.partition = None;
        login.expires_at = None;
        self.state = Value::Null;
        self.result = AccountResult::Reauth;
        self.next_at = 0;
        self.unbound_at = self.unbound_at.or(Some(now));
    }

    /// An account whose records are here and whose login is not, as after [`Self::unbind`].
    pub fn without_login(brand: Brand, profile: &str, cars: Vec<NioCar>, now: i64) -> Self {
        Self {
            login: SavedLogin {
                brand,
                token: String::new(),
                expires_at: None,
                user_id: String::new(),
                partition: None,
                device_id: String::new(),
                profile: profile.to_string(),
                vehicle_id: cars.first().map(|car| car.id.clone()),
                cars,
                last_renewed_at: None,
            },
            state: Value::Null,
            checked_at: None,
            rotated_at: None,
            extended_at: None,
            next_at: 0,
            result: AccountResult::Reauth,
            name: None,
            ordered: Vec::new(),
            missing_cars: BTreeMap::new(),
            unbound_at: Some(now),
        }
    }

    /// NIO asked to log in again.
    pub fn expired(&self) -> bool {
        self.result == AccountResult::Reauth
    }

    /// The name given to it, or its brand.
    pub fn title(&self) -> &str {
        self.name.as_deref().unwrap_or(self.login.brand.label())
    }
}

/// When to ask NIO again whether the login still works: every six hours, and on its expiry date.
pub fn next_visit(expires_at: Option<i64>, now: i64) -> i64 {
    let regular = now + 360 * MINUTE;
    match expires_at {
        Some(end) if end > now => end.min(regular),
        _ => regular,
    }
}

pub fn signed_in(site: &SiteLogin, now: i64) -> SavedAccount {
    let profile = derive_profile(&site.login.user_id);
    let login = crate::session::connect_login(None, &site.login, random_device_id(), profile);
    SavedAccount {
        next_at: next_visit(login.expires_at, now),
        login,
        state: site.state.clone(),
        checked_at: None,
        rotated_at: None,
        extended_at: None,
        result: AccountResult::Initial,
        name: None,
        ordered: Vec::new(),
        missing_cars: BTreeMap::new(),
        unbound_at: None,
    }
}

/// Track credential rotation separately from a longer cookie lifetime.
pub fn checked(prior: &SavedAccount, site: Option<&SiteLogin>, now: i64) -> SavedAccount {
    let old = &prior.login;
    let changed = site.is_some_and(|s| s.login.token != old.token);
    let other_user =
        site.is_some_and(|s| !old.user_id.is_empty() && s.login.user_id != old.user_id);
    let switched_without_user = changed && old.user_id.is_empty();
    if site.is_none() || other_user || switched_without_user {
        let mut next = prior.clone();
        next.checked_at = Some(now);
        next.result = AccountResult::Reauth;
        next.next_at = 0;
        return next;
    }
    let site = site.expect("checked above");
    let extended = old
        .expires_at
        .is_some_and(|old_exp| site.login.expires_at.unwrap_or(0) > old_exp);
    let result = if changed {
        AccountResult::Rotated
    } else if extended {
        AccountResult::Extended
    } else {
        AccountResult::Unchanged
    };
    let mut login = old.clone();
    login.token = site.login.token.clone();
    login.expires_at = site.login.expires_at;
    login.user_id = site.login.user_id.clone();
    if !changed && login.expires_at.is_none() {
        login.expires_at = old.expires_at;
    }
    // The date can be the seven days a browser keeps the cookie, so passing it proves nothing.
    login.expires_at = login.expires_at.filter(|end| *end > now);
    if result != AccountResult::Unchanged {
        login.last_renewed_at = Some(now);
    }
    let next_at = next_visit(login.expires_at, now);
    SavedAccount {
        result,
        login,
        state: site.state.clone(),
        checked_at: Some(now),
        rotated_at: if changed { Some(now) } else { prior.rotated_at },
        extended_at: if result == AccountResult::Extended {
            Some(now)
        } else {
            prior.extended_at
        },
        next_at,
        name: prior.name.clone(),
        ordered: prior.ordered.clone(),
        missing_cars: prior.missing_cars.clone(),
        unbound_at: prior.unbound_at,
    }
}
