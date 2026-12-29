use crate::guards::cookie_header_value;
use nio_auth::{vehicle_key, DockerAccountStore, SavedAccount};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Opening,
    Renewing,
    Verifying,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Opening => "opening",
            Self::Renewing => "renewing",
            Self::Verifying => "verifying",
        }
    }
}

pub struct SessionCore {
    store: Option<DockerAccountStore>,
    account: Option<SavedAccount>,
    pub phase: Phase,
    pub notice: String,
    pub verification: Option<Value>,
    pub restored: bool,
    pub alerts: Vec<Value>,
}

impl SessionCore {
    pub fn open(
        session_file: impl AsRef<Path>,
        key_file: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let store = DockerAccountStore::open(
            session_file.as_ref().to_path_buf(),
            key_file.as_ref().to_path_buf(),
        )
        .map_err(|e| e.to_string())?;
        let account = store.read().map_err(|e| e.to_string())?;
        let restored = account.is_some();
        Ok(Self {
            store: Some(store),
            account,
            phase: Phase::Idle,
            notice: String::new(),
            verification: None,
            restored,
            alerts: Vec::new(),
        })
    }

    pub fn memory(account: Option<SavedAccount>) -> Self {
        let restored = account.is_some();
        Self {
            store: None,
            account,
            phase: Phase::Idle,
            notice: String::new(),
            verification: None,
            restored,
            alerts: Vec::new(),
        }
    }

    pub fn account(&self) -> Option<&SavedAccount> {
        self.account.as_ref()
    }

    pub fn persist(&mut self, next: Option<SavedAccount>) -> Result<(), String> {
        if let Some(store) = self.store.as_ref() {
            store.write(next.as_ref()).map_err(|e| e.to_string())?;
        }
        self.account = next;
        Ok(())
    }

    pub fn has_active_account(&self) -> bool {
        self.account
            .as_ref()
            .is_some_and(|a| !matches!(a.result, nio_auth::AccountResult::Reauth))
    }

    pub fn start_login(&mut self) {
        self.phase = Phase::Opening;
    }

    pub fn finish_visit(&mut self) {
        self.phase = Phase::Idle;
    }

    pub fn logout(&mut self) -> Result<(), String> {
        self.persist(None)?;
        self.verification = None;
        self.notice.clear();
        Ok(())
    }

    pub fn workspace_key(&self) -> Option<String> {
        let login = &self.account.as_ref()?.login;
        Some(vehicle_key(
            &login.profile,
            login.vehicle_id.as_deref().unwrap_or("account"),
        ))
    }

    pub fn vehicles_json(&self) -> Vec<Value> {
        let Some(account) = self.account.as_ref() else {
            return vec![];
        };
        if matches!(account.result, nio_auth::AccountResult::Reauth) {
            return vec![];
        }
        let login = &account.login;
        login
            .cars
            .iter()
            .map(|car| {
                let mut obj = serde_json::Map::new();
                obj.insert("key".into(), json!(vehicle_key(&login.profile, &car.id)));
                obj.insert("id".into(), json!(car.id));
                obj.insert("name".into(), json!(car.name));
                if let Some(model) = &car.model {
                    obj.insert("model".into(), json!(model));
                }
                if let Some(image) = car.image_path(&login.profile) {
                    obj.insert("image".into(), json!(image));
                }
                obj.insert(
                    "selected".into(),
                    json!(Some(&car.id) == login.vehicle_id.as_ref()),
                );
                Value::Object(obj)
            })
            .collect()
    }

    pub fn public_state(&self) -> Value {
        let session = self.account.as_ref().map(|account| {
            let login = &account.login;
            json!({
                "expiresAt": login.expires_at,
                "checkedAt": account.checked_at,
                "rotatedAt": account.rotated_at,
                "extendedAt": account.extended_at,
                "nextAt": account.next_at,
                "result": account.result,
                "verification": self.verification,
                "restored": self.restored,
                "alerts": self.alerts,
                "workspaceKey": self.workspace_key(),
                "brand": login.brand,
                "vehicles": self.vehicles_json(),
            })
        });
        json!({
            "phase": self.phase.as_str(),
            "notice": self.notice,
            "session": session,
        })
    }
}

pub fn is_session_route(path: &str) -> bool {
    matches!(
        path,
        "/api/session"
            | "/api/verify"
            | "/api/select"
            | "/api/logout"
            | "/api/login/code"
            | "/api/login/native"
            | "/api/renew"
    )
}

/// Extracts a cookie value from a header; exposed for server request handling.
pub fn cookie(header: Option<&str>, name: &str) -> Option<String> {
    cookie_header_value(header, name).map(str::to_string)
}
