use crate::session::{
    connect_login, derive_profile, random_device_id, NioCar, SavedLogin, WebLogin,
};
use serde::{Deserialize, Serialize};

pub const LEAD_MS: i64 = 10 * 60_000;
pub const CHECK_MS: i64 = 6 * 3_600_000;
pub const BACKOFF_MS: i64 = 5 * 60_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub logged_in: bool,
    pub expires_at: Option<i64>,
    pub last_renewed_at: Option<i64>,
    pub message: String,
    pub cars: Vec<NioCar>,
    pub vehicle_id: Option<String>,
    pub vehicle_error: String,
}

/// Synchronous mirror of `scripts/nio-session.ts#NioSession`.
/// Callers perform the actual renewal/send IO and feed results back in.
#[derive(Debug, Clone, Default)]
pub struct SessionMachine {
    current: Option<SavedLogin>,
    retry_after: i64,
    next_check: i64,
    rejected: bool,
    message: String,
    vehicle_error: String,
    pending: bool,
}

impl SessionMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn current(&self) -> Option<&SavedLogin> {
        self.current.as_ref()
    }

    pub fn pending(&self) -> bool {
        self.pending
    }

    pub fn status(&self) -> AccountStatus {
        let login = self.current.as_ref();
        AccountStatus {
            logged_in: login.is_some(),
            expires_at: login.and_then(|l| l.expires_at),
            last_renewed_at: login.and_then(|l| l.last_renewed_at),
            message: self.message.clone(),
            cars: login.map(|l| l.cars.clone()).unwrap_or_default(),
            vehicle_id: login.and_then(|l| l.vehicle_id.clone()),
            vehicle_error: self.vehicle_error.clone(),
        }
    }

    pub fn restore(&mut self, login: Option<SavedLogin>, now: i64) {
        self.next_check = match login.as_ref().and_then(|l| l.expires_at) {
            Some(expires_at) => expires_at - LEAD_MS,
            None => now + CHECK_MS,
        };
        self.current = login;
        self.retry_after = 0;
        self.rejected = false;
        self.message.clear();
        self.vehicle_error.clear();
    }

    /// `connect`: returns the saved login for persistence, then restores it.
    pub fn connect(&mut self, login: &WebLogin, now: i64) -> SavedLogin {
        let same = if !login.user_id.is_empty() {
            self.current
                .as_ref()
                .is_some_and(|c| c.user_id == login.user_id)
        } else {
            self.current
                .as_ref()
                .is_some_and(|c| c.token == login.token)
        };
        let prior = if same { self.current.as_ref() } else { None };
        let profile = derive_profile(&login.user_id);
        let next = connect_login(prior, login, random_device_id(), profile);
        self.restore(Some(next.clone()), now);
        next
    }

    pub fn disconnect(&mut self) {
        self.current = None;
    }

    /// `setCars`: returns the updated login for persistence.
    pub fn set_cars(
        &mut self,
        cars: Vec<NioCar>,
        selected: Option<&str>,
    ) -> Result<SavedLogin, &'static str> {
        let Some(current) = self.current.as_mut() else {
            return Err("请先登录蔚来账号");
        };
        let wanted = selected
            .map(str::to_string)
            .or_else(|| current.vehicle_id.clone());
        let vehicle_id = cars
            .iter()
            .find(|car| Some(&car.id) == wanted.as_ref())
            .map(|car| car.id.clone())
            .or_else(|| {
                if cars.len() == 1 {
                    Some(cars[0].id.clone())
                } else {
                    None
                }
            });
        current.cars = cars;
        current.vehicle_id = vehicle_id;
        self.vehicle_error = if current.cars.is_empty() {
            "账号下未找到可用车辆".to_string()
        } else {
            String::new()
        };
        Ok(current.clone())
    }

    /// Start a renewal if allowed. Returns the prior login to renew from.
    pub fn begin_refresh(&mut self, force: bool, now: i64) -> Option<SavedLogin> {
        let prior = self.current.clone()?;
        if self.pending {
            return None;
        }
        if !force && (now < self.retry_after || (!self.rejected && now < self.next_check)) {
            return None;
        }
        self.retry_after = now + BACKOFF_MS;
        self.pending = true;
        Some(prior)
    }

    /// Apply a renewal result. Returns `Some(next)` when the session should be saved.
    pub fn complete_refresh(
        &mut self,
        prior: &SavedLogin,
        login: Option<WebLogin>,
        now: i64,
    ) -> Option<SavedLogin> {
        self.pending = false;
        let current = self.current.as_ref()?;
        if prior.token != current.token || prior.profile != current.profile {
            return None;
        }
        if let Some(next_login) = login.as_ref() {
            if !prior.user_id.is_empty() && next_login.user_id != prior.user_id {
                self.message = "官网账号已切换，请重新登录".to_string();
                return None;
            }
        }
        let rotated = login.as_ref().is_some_and(|l| l.token != prior.token);
        let extended = login.as_ref().is_some_and(|l| {
            prior
                .expires_at
                .is_some_and(|old| l.expires_at.unwrap_or(0) > old)
        });
        let new_expiry = login.as_ref().and_then(|l| l.expires_at);
        let insufficient = login.is_none()
            || (!rotated && (!extended || self.rejected))
            || new_expiry.is_some_and(|exp| exp <= now);
        if insufficient {
            let expired = self.rejected || prior.expires_at.is_some_and(|exp| exp <= now);
            self.message = if expired || login.is_none() {
                "官网会话需要重新登录".to_string()
            } else {
                "官网暂未签发新凭据".to_string()
            };
            self.next_check = match prior.expires_at {
                Some(expires_at) if !expired => expires_at.min(now + CHECK_MS),
                _ => now + CHECK_MS,
            };
            if expired || login.is_none() {
                self.retry_after = self.next_check;
            }
            return None;
        }
        let login = login.expect("checked above");
        let mut next = current.clone();
        next.token = login.token;
        if login.expires_at.is_some() {
            next.expires_at = login.expires_at;
        }
        if !login.user_id.is_empty() {
            next.user_id = login.user_id;
        }
        if login.partition.is_some() {
            next.partition = login.partition;
        }
        next.last_renewed_at = Some(now);
        self.next_check = match next.expires_at {
            Some(expires_at) => expires_at - LEAD_MS,
            None => now + CHECK_MS,
        };
        self.message.clear();
        self.rejected = false;
        self.current = Some(next.clone());
        Some(next)
    }

    pub fn fail_refresh(&mut self, prior: &SavedLogin) {
        self.pending = false;
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.token == prior.token)
        {
            self.message = "官网续期暂时失败，稍后自动重试".to_string();
        }
    }

    /// Mark the current token rejected after an upstream auth failure.
    pub fn reject_current(&mut self, login_token: &str) {
        if self
            .current
            .as_ref()
            .is_some_and(|c| c.token == login_token)
        {
            self.rejected = true;
        }
    }

    pub fn set_message(&mut self, message: &str) {
        self.message = message.to_string();
    }

    pub fn current_token_matches(&self, token: &str) -> bool {
        self.current.as_ref().is_some_and(|c| c.token == token)
    }
}
