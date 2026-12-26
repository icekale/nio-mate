use crate::session::{derive_profile, random_device_id, SavedLogin, WebLogin};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
}

/// `nextVisit(expiresAt, now)`
pub fn next_visit(expires_at: Option<i64>, now: i64) -> i64 {
    let Some(expires_at) = expires_at else {
        return now + 360 * MINUTE;
    };
    if now < expires_at - 10 * MINUTE {
        return expires_at - 10 * MINUTE;
    }
    if now >= expires_at {
        return now + 5 * MINUTE;
    }
    expires_at.min(now + 5 * MINUTE)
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
    }
}

/// Track credential rotation separately from a longer cookie lifetime.
pub fn checked(prior: &SavedAccount, site: Option<&SiteLogin>, now: i64) -> SavedAccount {
    let old = &prior.login;
    let changed = site.is_some_and(|s| s.login.token != old.token);
    let expired = site.is_some_and(|s| s.login.expires_at.is_some_and(|e| e <= now));
    let other_user =
        site.is_some_and(|s| !old.user_id.is_empty() && s.login.user_id != old.user_id);
    let switched_without_user = changed && old.user_id.is_empty();
    if site.is_none() || expired || other_user || switched_without_user {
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
    }
}
